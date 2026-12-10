use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use vr_core::{
    Capabilities, CarState, Control, Extras, Flag, Frame, PenaltyKind, SessionKind, SessionPhase,
    Setup, TrackSurface, Warning,
};

use crate::archive::SessionRecord;
use crate::chassis::{Chassis, ChassisTracker};
use crate::handling::HandlingTracker;
use crate::report::*;
use crate::strategy::{self, StrategyCall, StrategyReport};
use crate::timing::Timing;
use crate::trace::{LapTrace, TraceRecorder};
use crate::util::{mean, now_ms, positive, wrap_half};
use crate::{Event, EventKind, EventLog};

const MAX_LAPS_PER_CAR: usize = 200;
const MAX_GAP_SAMPLES: usize = 20;
const FUEL_LAPS_WINDOW: usize = 5;
const PACE_LAPS_WINDOW: usize = 3;
const TREND_LAPS_WINDOW: usize = 3;
/// How long to wait for the game to publish a lap time after the line crossing.
const PENDING_LAP_TIMEOUT_S: f64 = 3.0;
/// A lap timed by the crossings this close to the game's old time is the
/// same lap time.
const SAME_LAP_S: f64 = 0.2;
const NEARBY_WINDOW_S: f64 = 3.0;
/// Slower than this, the instant fuel consumption is not that of a lap.
const MIN_INSTANT_SPEED_MPS: f64 = 15.0;
/// A setting counts as changed once it rests for this long.
const ADJUSTMENT_REST_S: f64 = 1.5;
const MAX_ADJUSTMENTS: usize = 200;
/// Remaining laps of fuel at which to warn (when it does not reach the end).
const FUEL_WARN_LAPS: [u32; 3] = [5, 3, 1];
/// How often the fuel is checked, in session time.
const FUEL_CHECK_S: f64 = 1.0;
/// Less than this many laps of fuel spare at the finish is tight.
pub const FUEL_TIGHT_LAPS: f64 = 0.5;
/// The game shows no laps for a moment while a car is towed.
const LAP_DROP_S: f64 = 1.0;
/// Session time going back by more than this is a restart.
const RESTART_S: f64 = 5.0;

/// How often the strategy is looked at without anything having happened.
const STRATEGY_EVERY_S: f64 = 5.0;
/// A strategy call is a new one when it did not hold for so long.
const STRATEGY_FORGET_S: f64 = 60.0;
/// A car that moves further in a frame was put somewhere, not driven there.
const PIT_ENTRY_STEP: f64 = 0.01;
/// Entries into pit road kept to tell where it begins.
const PIT_ENTRIES: usize = 15;
/// Off the track again so soon is the same moment.
const OFF_TRACK_AGAIN_S: f64 = 3.0;
/// Slower than this a car on the track stands in the way.
const STOPPED_MPS: f64 = 30.0 / 3.6;
/// For so long: a car that turns round or pulls away is not stopped.
const STOPPED_S: f64 = 1.0;
/// Moving again: faster than this.
const MOVING_MPS: f64 = 50.0 / 3.6;
/// Nearer than this ahead the driver needs to know; further on it is still
/// out of sight, and the yellow tells.
const STOPPED_AHEAD_M: f64 = 600.0;
/// The player has to be driving.
const PLAYER_MOVING_MPS: f64 = 60.0 / 3.6;
/// Up to this far past the pit box it is behind; further, ahead again (round
/// the lap).
const STALL_PASSED_M: f64 = 100.0;

/// From one part of the lap to the next, across the line too (-0.5..0.5).
fn lap_step(from: f64, to: f64) -> f64 {
    let ahead = (to - from).rem_euclid(1.0);
    if ahead >= 0.5 { ahead - 1.0 } else { ahead }
}

/// From `was` to `pct` of the lap in a frame: driven, not put there.
fn driven(was: f64, pct: f64) -> bool {
    lap_step(was, pct).abs() < PIT_ENTRY_STEP
}

/// The track and its layout, as one name.
fn track_name(frame: &Frame) -> Option<String> {
    frame.session.track.as_ref().map(|t| match &t.config {
        Some(c) if !c.is_empty() => format!("{} - {}", t.name, c),
        _ => t.name.clone(),
    })
}

/// Entries into pit road kept for the track they were seen on, the latest.
fn remember_entries(
    kept: &mut (Option<String>, VecDeque<f64>),
    track: Option<String>,
    entered: &[f64],
) {
    let (on, seen) = kept;
    if *on != track {
        *on = track;
        seen.clear();
    }
    for pct in entered {
        if seen.len() == PIT_ENTRIES {
            seen.pop_front();
        }
        seen.push_back(*pct);
    }
}

/// The lap a box was called for, among new calls.
fn box_called(advice: &[StrategyCall]) -> Option<i32> {
    advice.iter().find_map(|a| match a {
        StrategyCall::BoxThisLap { lap } => Some(*lap),
        _ => None,
    })
}

/// What becomes of a box told for lap `told`.
#[derive(Debug, PartialEq)]
enum BoxTurn {
    Keep,
    /// Done with: the lap went by, or the car is in.
    Forget,
    /// The plan changed before the car came in: stay out, the next stop.
    StayOut(Option<i32>),
}

fn box_turn(
    told: i32,
    lap: Option<i32>,
    on_pit_road: bool,
    pit_this_lap: bool,
    changed: Option<&[i32]>,
) -> BoxTurn {
    if lap != Some(told) || on_pit_road || pit_this_lap {
        return BoxTurn::Forget;
    }
    match changed {
        Some(stops) => BoxTurn::StayOut(stops.iter().copied().find(|s| *s > told)),
        None => BoxTurn::Keep,
    }
}

/// The middle of parts of the lap, some of them maybe just across the line.
fn circular_median(parts: &VecDeque<f64>) -> Option<f64> {
    let first = *parts.front()?;
    let mut around: Vec<f64> = parts.iter().map(|p| first + lap_step(first, *p)).collect();
    around.sort_by(f64::total_cmp);
    let n = around.len();
    let middle = if n % 2 == 1 {
        around[n / 2]
    } else {
        (around[n / 2 - 1] + around[n / 2]) / 2.0
    };
    Some(middle.rem_euclid(1.0))
}

#[derive(Debug, Clone)]
struct PendingLap {
    lap: i32,
    prev_last_lap: Option<f64>,
    since_s: f64,
    fuel_used_l: Option<f64>,
    pit: bool,
    caution: bool,
    invalid: bool,
    position: Option<u32>,
}

#[derive(Debug, Clone, Default)]
struct CarTracker {
    laps: VecDeque<LapRecord>,
    last_completed: Option<i32>,
    last_seen_last_lap: Option<f64>,
    pending: Option<PendingLap>,
    pit_this_lap: bool,
    caution_this_lap: bool,
    /// Off the track since the lap began.
    off_this_lap: bool,
    /// The game's word on the lap a frame ago: it holds for the whole lap,
    /// and may be cleared only after the line.
    invalidated: Option<bool>,
    fuel_at_lap_start: Option<f64>,
    prev_on_pit_road: Option<bool>,
    /// Where on the lap the car was a frame ago.
    prev_pct: Option<f64>,
    /// Since when fewer laps are shown than before.
    dropped_since: Option<f64>,
    /// Since when the car stands on the track, and whether the player was
    /// told of it.
    stopped_since: Option<f64>,
    stop_told: bool,
    /// Who drove the car a frame ago, for which team, and whether it was out.
    driver: Option<String>,
    team: Option<String>,
    out: Option<bool>,
    /// Gap samples taken when the player crosses the line:
    /// (player lap, seconds this car is ahead of the player).
    gap_samples: VecDeque<(i32, f64)>,
    /// Stops this session and the lap of the last: kept apart from `laps`,
    /// which forgets the oldest.
    stops: u32,
    last_stop_lap: Option<i32>,
    /// The last lap pushed went through the pits.
    last_lap_pit: bool,
    /// The tyres the car was last seen on.
    compound: Option<String>,
    /// Since when the car is off the track or crawling (and which), and
    /// whether the player was told.
    trouble_since: Option<(&'static str, f64)>,
    trouble_told: bool,
}

impl CarTracker {
    fn clean_laps(&self) -> impl DoubleEndedIterator<Item = &LapRecord> {
        self.laps.iter().filter(|l| l.is_clean())
    }

    fn avg_clean_lap(&self, n: usize) -> Option<f64> {
        let times: Vec<f64> = self
            .clean_laps()
            .rev()
            .take(n)
            .filter_map(|l| l.time_s)
            .collect();
        mean(&times)
    }

    fn push_lap(&mut self, lap: LapRecord) {
        // Each run of laps through the pits is one stop.
        if lap.pit && !self.last_lap_pit {
            self.stops += 1;
            self.last_stop_lap = Some(lap.lap);
        }
        self.last_lap_pit = lap.pit;
        if self.laps.len() == MAX_LAPS_PER_CAR {
            self.laps.pop_front();
        }
        self.laps.push_back(lap);
    }
}

/// Accumulated race state. Feed frames with [`RaceState::ingest`]; query with
/// the methods in `api.rs` (via [`crate::RaceApi`]).
#[derive(Debug, Clone)]
pub struct RaceState {
    /// What is called without being asked, beyond flags, places and stops.
    alerts: crate::alerts::Alerts,
    game: String,
    source: SourceKind,
    capabilities: Capabilities,
    connected: bool,
    frame: Option<Frame>,
    ingested_at_ms: Option<i64>,
    frames_ingested: u64,
    session_num: Option<i32>,
    cars: HashMap<usize, CarTracker>,
    events: EventLog,
    prev_flags: BTreeSet<Flag>,
    prev_phase: Option<SessionPhase>,
    prev_position: Option<u32>,
    prev_incidents: Option<i32>,
    /// The player's car was off the track a frame ago, and when it last left.
    prev_off: Option<bool>,
    off_told_s: Option<f64>,
    /// The player's pace flags a frame ago.
    prev_pace: Vec<String>,
    best_lap_s: Option<f64>,
    /// Rain over the last minutes: session time and precipitation (0..1).
    rain: VecDeque<(f64, f64)>,
    session_uid: Option<i64>,
    /// Sequence number of the last event before this session.
    session_start_seq: u64,
    extras: Option<Extras>,
    handling: HandlingTracker,
    /// The live values of the last minutes (`vr live --last`).
    pub(crate) live_history: crate::live::LiveHistory,
    traces: TraceRecorder,
    timing: Timing,
    chassis: ChassisTracker,
    /// Pit loss of earlier sessions on the track.
    prior_pit_loss: Option<f64>,
    /// When a strategy call last held, by key.
    strategy_calls: BTreeMap<String, f64>,
    /// When the strategy was looked at.
    strategy_at: f64,
    plan: Option<Vec<i32>>,
    /// The lap the driver was told to box at the end of.
    box_told: Option<i32>,
    /// Where cars entered pit road (part of the lap), on the track named.
    pit_entries: (Option<String>, VecDeque<f64>),
    adjustments: Vec<Adjustment>,
    /// In-car settings as of the last resting value.
    controls: BTreeMap<String, f64>,
    /// Settings being turned: value and since when.
    turning: BTreeMap<String, (f64, f64)>,
    damage: BTreeSet<Warning>,
    wetness: Option<vr_core::Wetness>,
    fuel_warned: Option<u32>,
    /// The fuel at half distance was told.
    fuel_half_told: bool,
    fuel_checked_s: Option<f64>,
    /// The car and the player's lap when the gap ahead (0) and behind (1)
    /// was last told.
    gap_told: [Option<(usize, i32)>; 2],
    /// Sessions that ended and were not taken away yet.
    finished: Vec<SessionRecord>,
    /// The car followed as the rival, as it was named; kept from session to
    /// session.
    pub(crate) rival: Option<String>,
    /// The leader of the player's class as last told (or first seen), and
    /// the one leading now since when.
    leader_told: Option<usize>,
    leader_seen: Option<(usize, f64)>,
    /// The lap the pit limiter was last reminded on.
    limiter_told: Option<i32>,
}

/// A car off the track or crawling this long ahead is told.
pub const TROUBLE_S: f64 = 1.0;
/// Slower than this share of the lap's average speed is crawling.
pub const CRAWLING: f64 = 0.3;

/// The pit limiter is reminded within this part of the lap before the pit
/// entry.
pub const LIMITER_REMIND: f64 = 0.06;

/// A new leader of the class is told once it has led this long.
pub const LEADER_HOLD_S: f64 = 5.0;

/// The gap to one side is told at most every this many laps.
const GAP_CALL_LAPS: i32 = 3;
/// Closing in on a car ahead nearer than this is told.
const GAP_AHEAD_CALL_S: f64 = 5.0;
/// A car behind nearer than this is told closing in or dropping back.
const GAP_BEHIND_CALL_S: f64 = 3.0;
/// Shrinking by this much a lap is closing in.
const GAP_CLOSING_S: f64 = 0.1;
/// Growing by this much a lap is pulling away.
const GAP_AWAY_S: f64 = 0.2;

/// How far back the rain trend looks, in seconds of session time.
const RAIN_WINDOW_S: f64 = 120.0;
/// Changes smaller than this per minute are steady rain.
const RAIN_STEADY_PER_MIN: f64 = 0.01;

impl RaceState {
    pub fn new(game: impl Into<String>, source: SourceKind, capabilities: Capabilities) -> Self {
        Self {
            game: game.into(),
            source,
            capabilities,
            connected: false,
            frame: None,
            ingested_at_ms: None,
            frames_ingested: 0,
            session_num: None,
            cars: HashMap::new(),
            events: EventLog::default(),
            prev_flags: BTreeSet::new(),
            prev_phase: None,
            prev_position: None,
            prev_incidents: None,
            prev_off: None,
            off_told_s: None,
            prev_pace: Vec::new(),
            best_lap_s: None,
            rain: VecDeque::new(),
            session_uid: None,
            session_start_seq: 0,
            extras: None,
            handling: HandlingTracker::default(),
            live_history: Default::default(),
            traces: TraceRecorder::default(),
            timing: Timing::default(),
            chassis: ChassisTracker::default(),
            alerts: Default::default(),
            prior_pit_loss: None,
            strategy_calls: BTreeMap::new(),
            strategy_at: 0.0,
            plan: None,
            box_told: None,
            gap_told: [None; 2],
            pit_entries: (None, VecDeque::new()),
            adjustments: Vec::new(),
            controls: BTreeMap::new(),
            turning: BTreeMap::new(),
            damage: BTreeSet::new(),
            wetness: None,
            fuel_warned: None,
            fuel_half_told: false,
            fuel_checked_s: None,
            finished: Vec::new(),
            rival: None,
            leader_told: None,
            leader_seen: None,
            limiter_told: None,
        }
    }

    pub fn set_extras(&mut self, extras: Extras) {
        self.extras = Some(extras);
    }

    pub fn extras(&self) -> Option<&Extras> {
        self.extras.as_ref()
    }

    pub fn setup_now(&self) -> Option<&Setup> {
        self.extras.as_ref()?.setup.as_ref()
    }

    pub fn adjustments(&self) -> &[Adjustment] {
        &self.adjustments
    }

    pub(crate) fn controls(&self) -> Vec<Control> {
        self.frame
            .as_ref()
            .and_then(|f| f.player.as_ref())
            .map(|p| p.car.controls.clone())
            .unwrap_or_default()
    }

    pub(crate) fn handling_tracker(&self) -> &HandlingTracker {
        &self.handling
    }

    /// Events of the session in progress.
    pub(crate) fn session_events(&self) -> Vec<Event> {
        self.events.since(self.session_start_seq, usize::MAX)
    }

    pub(crate) fn timing(&self) -> &Timing {
        &self.timing
    }

    /// Laps completed since the last call, place by place.
    pub fn take_traces(&mut self) -> Vec<LapTrace> {
        self.traces.take()
    }

    /// Sessions that ended since the last call.
    pub fn take_finished(&mut self) -> Vec<SessionRecord> {
        std::mem::take(&mut self.finished)
    }

    /// Rain per minute over the last two minutes; `None` until there are
    /// two minutes of it.
    pub fn rain_trend(&self) -> Option<RainTrend> {
        let &(t1, r1) = self.rain.back()?;
        let &(t0, r0) = self.rain.iter().find(|(t, _)| t1 - t <= RAIN_WINDOW_S)?;
        if t1 - t0 < RAIN_WINDOW_S * 0.9 {
            return None;
        }
        let per_min = (r1 - r0) / (t1 - t0) * 60.0;
        Some(RainTrend {
            per_min,
            direction: if per_min > RAIN_STEADY_PER_MIN {
                RainDirection::Rising
            } else if per_min < -RAIN_STEADY_PER_MIN {
                RainDirection::Easing
            } else {
                RainDirection::Steady
            },
        })
    }

    fn track_rain(&mut self, frame: &Frame) {
        let Some(r) = frame.weather.as_ref().and_then(|w| w.precipitation) else {
            return;
        };
        let t = frame.session.time_s;
        // One sample every few seconds is plenty.
        if self
            .rain
            .back()
            .is_some_and(|(last, _)| t - last < 5.0 && t >= *last)
        {
            return;
        }
        if self.rain.back().is_some_and(|(last, _)| t < *last) {
            self.rain.clear();
        }
        self.rain.push_back((t, r));
        while self
            .rain
            .front()
            .is_some_and(|(old, _)| t - old > RAIN_WINDOW_S + 10.0)
        {
            self.rain.pop_front();
        }
    }

    /// Update the adapter identity once the real source is opened.
    pub fn set_source(&mut self, game: impl Into<String>, capabilities: Capabilities) {
        self.game = game.into();
        self.capabilities = capabilities;
    }

    pub fn set_connected(&mut self, connected: bool) {
        self.connected = connected;
    }

    pub fn frame(&self) -> Option<&Frame> {
        self.frame.as_ref()
    }

    pub fn event_log(&self) -> &EventLog {
        &self.events
    }

    /// Notes something that happened outside the telemetry (a command to the
    /// game), at the race's time, and returns it to publish.
    pub fn note(&mut self, kind: EventKind, text: String) -> Option<Event> {
        let (t, ts) = self
            .frame
            .as_ref()
            .map_or((0.0, now_ms()), |f| (f.session.time_s, f.timestamp_ms));
        self.events.push(t, ts, kind, text);
        self.events.last(1).pop()
    }

    pub fn frames_ingested(&self) -> u64 {
        self.frames_ingested
    }

    pub fn ingest(&mut self, frame: Frame) {
        self.ingest_at(frame, now_ms());
    }

    /// Like [`RaceState::ingest`] with an explicit wall clock (for tests).
    pub fn ingest_at(&mut self, frame: Frame, now_ms: i64) {
        self.connected = true;
        let t = frame.session.time_s;
        let ts = frame.timestamp_ms;

        let before = self.events.last_seq();
        // A restart keeps the session number.
        let restarted = self.session_uid != frame.session.uid
            || self
                .frame
                .as_ref()
                .is_some_and(|f| t < f.session.time_s - RESTART_S);
        if self.session_num != Some(frame.session.session_num) || restarted {
            if self.session_num.is_some() {
                let ended = SessionRecord::of(self);
                self.finished.extend(ended);
                self.reset_session();
            }
            self.session_num = Some(frame.session.session_num);
            self.session_uid = frame.session.uid;
            self.events.push(
                t,
                ts,
                EventKind::SessionChanged {
                    session_num: frame.session.session_num,
                    kind: frame.session.kind,
                },
                format!("session: {}", kind_label(frame.session.kind)),
            );
        }

        self.detect_session_events(&frame);
        self.track_laps(&frame);
        self.detect_player_events(&frame);
        self.detect_stopped(&frame);
        self.detect_field_events(&frame);
        self.track_rain(&frame);
        self.handling.ingest(&frame);
        self.chassis.ingest(&frame);
        self.traces.ingest(&frame);
        self.timing.ingest(&frame);
        self.detect_car_events(&frame);
        // Traffic needs the cars around, which costs a little: not every frame.
        let traffic = self
            .alerts
            .wants_traffic(t)
            .then(|| self.nearby(&frame, Some(crate::alerts::TRAFFIC_WINDOW_S)));
        for (kind, text) in self.alerts.ingest(&frame, traffic.as_deref()) {
            self.events.push(t, ts, kind, text);
        }

        if let Some(e) = self.limiter_reminder(&frame) {
            self.events.push(t, ts, e.0, e.1);
        }
        self.frame = Some(frame);
        self.ingested_at_ms = Some(now_ms);
        self.frames_ingested += 1;
        self.warn_fuel();
        // Laps and stops are what changes the strategy.
        let moved = self.events.since(before, usize::MAX).iter().any(|e| {
            matches!(
                e.kind,
                EventKind::LapCompleted { .. }
                    | EventKind::PitEntry { .. }
                    | EventKind::PitExit { .. }
                    | EventKind::FlagRaised { .. }
            )
        });
        // Others' stops show without an event.
        let t = self.frame.as_ref().map_or(0.0, |f| f.session.time_s);
        if moved || !(0.0..STRATEGY_EVERY_S).contains(&(t - self.strategy_at)) {
            self.strategy_at = t;
            self.watch_strategy();
        }
        let mut history = std::mem::take(&mut self.live_history);
        history.sample(self);
        self.live_history = history;
    }

    /// Track and car, once both are known.
    pub fn track_and_car(&self) -> Option<(String, String)> {
        let f = self.frame.as_ref()?;
        Some((
            self.session_summary(f).track?,
            f.player_car()?.car_name.clone()?,
        ))
    }

    /// What the wheels did, if the game tells.
    pub fn chassis(&self) -> Option<Chassis> {
        self.chassis.get()
    }

    pub fn set_prior_pit_loss(&mut self, seconds: Option<f64>) {
        self.prior_pit_loss = seconds;
    }

    /// The lap the plan stops at the end of, if one is to come.
    pub(crate) fn next_stop(&self) -> Option<i32> {
        let lap = self.frame.as_ref()?.player_car()?.lap?;
        self.plan.as_ref()?.iter().copied().find(|s| *s >= lap)
    }

    pub(crate) fn strategy_report(&self) -> StrategyReport {
        strategy::strategy(self, self.prior_pit_loss)
    }

    /// Tells about strategy calls once, when they begin to hold.
    fn watch_strategy(&mut self) {
        let Some((t, ts)) = self
            .frame
            .as_ref()
            .filter(|f| f.session.phase == SessionPhase::Racing)
            .map(|f| (f.session.time_s, f.timestamp_ms))
        else {
            return;
        };
        let r = self.strategy_report();
        let mut advice: Vec<StrategyCall> = r
            .calls
            .iter()
            .filter(|c| !self.strategy_calls.contains_key(&c.key()))
            .cloned()
            .collect();
        // One that comes and goes is told once.
        for c in &r.calls {
            self.strategy_calls.insert(c.key(), t);
        }
        self.strategy_calls
            .retain(|_, last| (0.0..STRATEGY_FORGET_S).contains(&(t - *last)));
        let best = r.plans.first().map(|p| p.stops.clone());
        // Told to box: that is the plan now, and its end is told.
        if let Some(lap) = box_called(&advice) {
            self.box_told = Some(lap);
            if let Some(stops) = &best {
                self.plan = Some(stops.clone());
            }
        } else if let Some(told) = self.box_told {
            let player = self.frame.as_ref().and_then(|f| f.player_car());
            let changed = best.filter(|_| !strategy::still_boxing(&r, told));
            match box_turn(
                told,
                player.and_then(|c| c.lap),
                player.is_some_and(|c| c.on_pit_road),
                player.is_some_and(|c| self.cars.get(&c.idx).is_some_and(|t| t.pit_this_lap)),
                changed.as_deref(),
            ) {
                BoxTurn::Keep => {}
                BoxTurn::Forget => self.box_told = None,
                BoxTurn::StayOut(next) => {
                    self.box_told = None;
                    self.plan = changed;
                    advice.push(StrategyCall::StayOut { next });
                    // Should it come back, it is told again.
                    self.strategy_calls.remove("box");
                }
            }
        }
        if let Some(stops) = strategy::new_plan(self.plan.as_deref(), &r.plans) {
            self.plan = Some(stops.clone());
            advice.push(StrategyCall::Plan { stops });
        }
        for a in advice {
            let text = a.text();
            self.events
                .push(t, ts, EventKind::Strategy { advice: a }, text);
        }
    }

    /// Settings, damage, weather: what the driver should hear about.
    fn detect_car_events(&mut self, frame: &Frame) {
        let t = frame.session.time_s;
        let ts = frame.timestamp_ms;
        let wet = frame.weather.as_ref().and_then(|w| w.wetness);
        if let (Some(from), Some(to)) = (self.wetness, wet)
            && from != to
        {
            let (from, to) = (from.to_string(), to.to_string());
            let text = format!("track now {to} (was {from})");
            self.events
                .push(t, ts, EventKind::WeatherChanged { from, to }, text);
        }
        if wet.is_some() {
            self.wetness = wet;
        }
        let Some(p) = &frame.player else { return };
        let lap = frame.player_car().and_then(|c| c.lap);
        for c in &p.car.controls {
            self.track_control(c, t, ts, lap);
        }

        // With the engine off, pressures are low without any damage.
        let stalled = p.car.warnings.contains(&Warning::Stalled);
        let damage: BTreeSet<Warning> = p
            .car
            .warnings
            .iter()
            .copied()
            .filter(|w| w.is_damage() && (!stalled || *w == Warning::Damage))
            .collect();
        for w in damage.difference(&self.damage) {
            self.events.push(
                t,
                ts,
                EventKind::Damage { warning: *w },
                format!("car warning: {}", warning_label(*w)),
            );
        }
        self.damage = damage;
    }

    /// Settings are turned through several steps: only where they come to
    /// rest counts.
    fn track_control(&mut self, c: &Control, t: f64, ts: i64, lap: Option<i32>) {
        let Some(was) = self.controls.get(&c.id).copied() else {
            self.controls.insert(c.id.clone(), c.value);
            return;
        };
        if was == c.value {
            self.turning.remove(&c.id);
            return;
        }
        let resting = self.turning.entry(c.id.clone()).or_insert((c.value, t));
        if resting.0 != c.value {
            *resting = (c.value, t);
        }
        if t - resting.1 < ADJUSTMENT_REST_S {
            return;
        }
        self.turning.remove(&c.id);
        self.controls.insert(c.id.clone(), c.value);
        if self.adjustments.len() == MAX_ADJUSTMENTS {
            self.adjustments.remove(0);
        }
        self.adjustments.push(Adjustment {
            session_time_s: t,
            lap,
            control: c.id.clone(),
            from: was,
            to: c.value,
        });
        let fmt = crate::advice::fmt_value;
        self.events.push(
            t,
            ts,
            EventKind::Adjustment {
                control: c.id.clone(),
                from: was,
                to: c.value,
            },
            format!("{} {} -> {}", c.id, fmt(was), fmt(c.value)),
        );
    }

    fn warn_fuel(&mut self) {
        let Some(f) = &self.frame else { return };
        let t = f.session.time_s;
        if f.session.kind != SessionKind::Race
            || !f.player.as_ref().is_some_and(|p| p.on_track)
            || self
                .fuel_checked_s
                .is_some_and(|last| (0.0..FUEL_CHECK_S).contains(&(t - last)))
        {
            return;
        }
        let Some(fuel) = self.fuel_info(f) else {
            return;
        };
        let ts = f.timestamp_ms;
        self.fuel_checked_s = Some(t);
        let (Some(laps), FuelBasis::History) = (fuel.laps_of_fuel, fuel.basis) else {
            return;
        };
        let short = fuel.to_finish_l.is_some_and(|l| l > 0.0);
        // The lowest threshold reached.
        let reached = FUEL_WARN_LAPS
            .into_iter()
            .filter(|n| short && laps < f64::from(*n) + 0.5)
            .min();
        match (reached, self.fuel_warned) {
            (Some(n), warned) if warned.is_none_or(|w| n < w) => {
                self.fuel_warned = Some(n);
                self.events.push(
                    t,
                    ts,
                    EventKind::FuelLow { laps },
                    format!("fuel for {laps:.1} more laps, short of the finish"),
                );
            }
            // Refuelled, or the race got shorter.
            (None, Some(_)) => self.fuel_warned = None,
            _ => {}
        }
        self.fuel_half_way(&fuel, t, ts);
    }

    /// The fuel told once, at half distance of a race (or half time): it
    /// reaches the finish, just, with a lap's target, or not at all.
    fn fuel_half_way(&mut self, fuel: &FuelInfo, t: f64, ts: i64) {
        let Some(f) = &self.frame else { return };
        let s = &f.session;
        let half = match (
            s.time_remaining_s,
            s.time_total_s,
            s.laps_remaining,
            s.laps_total,
        ) {
            (Some(left), Some(total), _, _) if left > 0.0 && total > 0.0 => left <= total / 2.0,
            (_, _, Some(left), Some(total)) if left > 0 && total > 0 => left * 2 <= total,
            _ => false,
        };
        if self.fuel_half_told || !half || s.phase != SessionPhase::Racing {
            return;
        }
        let (Some(per_lap), Some(to_finish), Some(stops)) =
            (fuel.per_lap_l, fuel.to_finish_l, fuel.stops_needed)
        else {
            return;
        };
        self.fuel_half_told = true;
        let saving = fuel.saving();
        let state = if to_finish <= -FUEL_TIGHT_LAPS * per_lap {
            "ok"
        } else if to_finish <= 0.0 {
            "tight"
        } else if saving.is_some() {
            "save"
        } else {
            "stop"
        };
        let target = fuel.save_target_l.filter(|_| state == "save");
        let text = match (state, target) {
            ("save", Some(l)) => format!(
                "fuel at half distance: {l:.2}L/lap ({:.0}% less) for one stop fewer",
                saving.unwrap_or(0.0) * 100.0
            ),
            ("stop", _) => format!("fuel at half distance: {stops} stop(s) needed"),
            (s, _) => format!(
                "fuel at half distance: {s}, {:+.1}L at the finish",
                -to_finish
            ),
        };
        self.events.push(
            t,
            ts,
            EventKind::FuelCheck {
                state: state.into(),
                per_lap_l: per_lap,
                to_finish_l: to_finish,
                stops,
                target_per_lap_l: target,
            },
            text,
        );
    }

    fn reset_session(&mut self) {
        self.cars.clear();
        self.prev_flags.clear();
        self.prev_phase = None;
        self.prev_position = None;
        self.prev_incidents = None;
        self.prev_off = None;
        self.off_told_s = None;
        self.prev_pace.clear();
        self.best_lap_s = None;
        self.rain.clear();
        self.session_start_seq = self.events.last_seq();
        self.handling = HandlingTracker::default();
        self.live_history.clear();
        self.traces.restart();
        self.timing.restart();
        self.chassis = ChassisTracker::default();
        self.alerts = Default::default();
        self.strategy_calls.clear();
        self.plan = None;
        self.box_told = None;
        self.adjustments.clear();
        self.controls.clear();
        self.turning.clear();
        self.damage.clear();
        self.wetness = None;
        self.fuel_warned = None;
        self.fuel_half_told = false;
        self.fuel_checked_s = None;
        self.gap_told = [None; 2];
        self.leader_told = None;
        self.leader_seen = None;
        self.limiter_told = None;
    }

    fn detect_session_events(&mut self, frame: &Frame) {
        let t = frame.session.time_s;
        let ts = frame.timestamp_ms;
        let phase = frame.session.phase;
        if let Some(prev) = self.prev_phase
            && prev != phase
        {
            self.events.push(
                t,
                ts,
                EventKind::PhaseChanged {
                    from: prev,
                    to: phase,
                },
                format!("session phase: {}", phase_label(phase)),
            );
        }
        self.prev_phase = Some(phase);

        let flags: BTreeSet<Flag> = frame.session.flags.iter().copied().collect();
        for f in flags.difference(&self.prev_flags) {
            self.events.push(
                t,
                ts,
                EventKind::FlagRaised { flag: *f },
                format!("{} flag", flag_label(*f)),
            );
        }
        for f in self.prev_flags.difference(&flags) {
            if *f == Flag::Green {
                // "Green cleared" is implied by whatever flag replaced it.
                continue;
            }
            self.events.push(
                t,
                ts,
                EventKind::FlagCleared { flag: *f },
                format!("{} flag cleared", flag_label(*f)),
            );
        }
        self.prev_flags = flags;
    }

    fn track_laps(&mut self, frame: &Frame) {
        let t = frame.session.time_s;
        let ts = frame.timestamp_ms;
        let caution = frame.session.flags.iter().any(|f| {
            matches!(
                f,
                Flag::Yellow | Flag::Caution | Flag::YellowWaving | Flag::Red
            )
        });
        let player_idx = frame.player_car_idx;
        let player_fuel = frame.player.as_ref().and_then(|p| p.fuel_l);
        let neighbours = self.neighbour_idxs(frame);
        let leader = class_leader(frame);
        let mut new_events = Vec::new();
        let mut player_completed: Option<i32> = None;
        let mut entered = Vec::new();

        for car in &frame.cars {
            let is_player = Some(car.idx) == player_idx;
            let tr = self.cars.entry(car.idx).or_default();

            // Pit road transitions.
            if let Some(prev) = tr.prev_on_pit_road
                && prev != car.on_pit_road
                && (is_player || neighbours.contains(&car.idx) || leader == Some(car.idx))
            {
                let (number, driver) = (car.number.clone(), car.driver.clone());
                let is_leader = !is_player && leader == Some(car.idx);
                let who = if is_player {
                    "you".to_string()
                } else if is_leader {
                    format!("the leader #{} {}", number, driver)
                } else {
                    format!("#{} {}", number, driver)
                };
                if car.on_pit_road {
                    new_events.push((
                        EventKind::PitEntry {
                            car_idx: car.idx,
                            number,
                            driver,
                            is_player,
                            is_leader,
                        },
                        format!("pit in: {who}"),
                    ));
                } else {
                    new_events.push((
                        EventKind::PitExit {
                            car_idx: car.idx,
                            number,
                            driver,
                            is_player,
                        },
                        format!("pit out: {who}"),
                    ));
                }
            }
            // Where pit road begins: driven into, not reset into the box.
            if tr.prev_on_pit_road == Some(false)
                && car.on_pit_road
                && let (Some(was), Some(pct)) = (tr.prev_pct, car.lap_dist_pct)
                && driven(was, pct)
            {
                entered.push(pct);
            }
            tr.prev_pct = car.lap_dist_pct;
            tr.prev_on_pit_road = Some(car.on_pit_road);
            tr.pit_this_lap |= car.on_pit_road;
            tr.caution_this_lap |= caution;
            let off = car.surface == TrackSurface::OffTrack;
            tr.off_this_lap |= off;

            // Line crossing.
            let done = car.laps_completed.filter(|done| {
                if tr.last_completed.is_none_or(|prev| *done >= prev) {
                    tr.dropped_since = None;
                    return true;
                }
                // Believed once it lasts.
                t - *tr.dropped_since.get_or_insert(t) >= LAP_DROP_S
            });
            if let Some(done) = done {
                match tr.last_completed {
                    Some(prev) if done > prev => {
                        let fuel_used_l = if is_player {
                            match (tr.fuel_at_lap_start, player_fuel) {
                                (Some(start), Some(now)) if start >= now => Some(start - now),
                                _ => None,
                            }
                        } else {
                            None
                        };
                        tr.pending = Some(PendingLap {
                            lap: done,
                            prev_last_lap: tr.last_seen_last_lap,
                            since_s: t,
                            fuel_used_l,
                            pit: tr.pit_this_lap,
                            caution: tr.caution_this_lap,
                            invalid: tr.off_this_lap || tr.invalidated == Some(true),
                            position: car.position,
                        });
                        tr.pit_this_lap = car.on_pit_road;
                        tr.caution_this_lap = caution;
                        tr.off_this_lap = off;
                        if is_player {
                            tr.fuel_at_lap_start = player_fuel;
                            player_completed = Some(done);
                        }
                    }
                    Some(prev) if done < prev => {
                        // Back to the pits: the laps driven so far stay.
                        tr.dropped_since = None;
                        tr.pending = None;
                        tr.pit_this_lap = car.on_pit_road;
                        tr.caution_this_lap = caution;
                        tr.off_this_lap = off;
                        tr.gap_samples.clear();
                        tr.fuel_at_lap_start = player_fuel.filter(|_| is_player);
                    }
                    None if is_player => tr.fuel_at_lap_start = player_fuel,
                    _ => {}
                }
                tr.last_completed = Some(done);
            }

            // Resolve a pending lap once the game publishes the new lap time.
            if let Some(p) = tr.pending.clone() {
                let last = positive(car.last_lap_s);
                let changed = last.is_some() && last != p.prev_last_lap;
                let timed_out = t - p.since_s > PENDING_LAP_TIMEOUT_S;
                if changed || timed_out {
                    // Still the old time: the game did not tell this lap's
                    // (after the flag it never does). The crossings tell it,
                    // to a frame; a lap within a frame of the last one is the
                    // game's.
                    let crossed = tr
                        .laps
                        .back()
                        .map(|l| p.since_s - l.session_time_s)
                        .filter(|d| *d > 0.0);
                    let time_s = match (changed, last, crossed) {
                        (false, Some(l), Some(c)) if (c - l).abs() > SAME_LAP_S => Some(c),
                        _ => last,
                    };
                    tr.push_lap(LapRecord {
                        lap: p.lap,
                        time_s,
                        fuel_used_l: p.fuel_used_l,
                        pit: p.pit,
                        caution: p.caution,
                        position: p.position,
                        session_time_s: p.since_s,
                        invalid: p.invalid,
                    });
                    tr.pending = None;
                    if is_player {
                        new_events.push((
                            EventKind::LapCompleted {
                                lap: p.lap,
                                time_s,
                                position: p.position,
                            },
                            format!(
                                "lap {} {}",
                                p.lap,
                                time_s
                                    .map(crate::render::fmt_lap)
                                    .unwrap_or_else(|| "--".into())
                            ),
                        ));
                        if let Some(lt) = time_s
                            && self.best_lap_s.is_none_or(|b| lt < b - 0.0005)
                        {
                            if self.best_lap_s.is_some() {
                                new_events.push((
                                    EventKind::PersonalBest {
                                        lap: p.lap,
                                        time_s: lt,
                                    },
                                    format!("personal best {}", crate::render::fmt_lap(lt)),
                                ));
                            }
                            self.best_lap_s = Some(lt);
                        }
                    }
                }
            }
            if let Some(l) = positive(car.last_lap_s) {
                tr.last_seen_last_lap = Some(l);
            }
            tr.invalidated = car.extra.lap_invalidated;
        }

        if let Some(lap) = player_completed
            && frame.session.kind == SessionKind::Race
        {
            self.sample_gaps(frame, lap);
            new_events.extend(self.gap_trends(frame, lap));
            new_events.extend(self.rival_lap(frame));
        }

        for (kind, text) in new_events {
            self.events.push(t, ts, kind, text);
        }
        if !entered.is_empty() {
            self.learn_pit_entry(frame, &entered);
        }
    }

    /// Pit road begins where the cars enter it, on this track.
    fn learn_pit_entry(&mut self, frame: &Frame, entered: &[f64]) {
        let track = self.session_summary(frame).track;
        remember_entries(&mut self.pit_entries, track, entered);
    }

    /// Where pit road begins, as part of the lap, once a car was seen to
    /// enter it on the frame's track (another track's entry says nothing).
    pub(crate) fn pit_entry(&self, frame: &Frame) -> Option<f64> {
        let (on, seen) = &self.pit_entries;
        if *on != track_name(frame) {
            return None;
        }
        circular_median(seen)
    }

    /// The gaps worth telling at the line: closing in on the car ahead, the
    /// car behind closing or dropping back; each side every few laps.
    fn gap_trends(&mut self, frame: &Frame, lap: i32) -> Vec<(EventKind, String)> {
        let mut out = Vec::new();
        for (side, offset) in [(0, -1), (1, 1)] {
            let Some(g) = self.adjacent(frame, offset) else {
                continue;
            };
            // Each car every few laps; a new car there, or the race gone
            // back, is told at once.
            if self.gap_told[side]
                .is_some_and(|(car, l)| car == g.car.idx && (0..GAP_CALL_LAPS).contains(&(lap - l)))
            {
                continue;
            }
            let (Some(gap), Some(trend)) = (g.gap_s, g.trend_s_per_lap) else {
                continue;
            };
            if g.laps != 0 || g.on_pit_road {
                continue;
            }
            // The limits count as reached: gaps are sums of floats.
            let within = |limit: f64| gap <= limit + 1e-9;
            let closing = trend <= -GAP_CLOSING_S + 1e-9;
            let kind = match side {
                0 if within(GAP_AHEAD_CALL_S) && closing => "catching",
                1 if within(GAP_BEHIND_CALL_S) && closing => "caught",
                1 if within(GAP_BEHIND_CALL_S) && trend >= GAP_AWAY_S - 1e-9 => "pulling_away",
                _ => continue,
            };
            self.gap_told[side] = Some((g.car.idx, lap));
            let text = format!(
                "{kind}: #{} {} {gap:.1}s, {trend:+.2}s/lap",
                g.car.number, g.car.driver
            );
            out.push((
                EventKind::GapTrend {
                    car_idx: g.car.idx,
                    number: g.car.number.clone(),
                    driver: g.car.driver.clone(),
                    kind: kind.into(),
                    gap_s: gap,
                    trend_s_per_lap: trend,
                },
                text,
            ));
        }
        out
    }

    /// Where the rival is, at each of the player's laps of a race.
    fn rival_lap(&self, frame: &Frame) -> Option<(EventKind, String)> {
        let r = self.rival_now(frame)?;
        let gap_s = r.ahead_s?;
        // A dead heat keeps its side: -0.0 is behind.
        let side = if gap_s.is_sign_positive() {
            "ahead"
        } else {
            "behind"
        };
        let mut text = format!(
            "rival #{} {} {:.1}s {side}",
            r.car.number,
            r.car.driver,
            gap_s.abs()
        );
        if r.gap.laps != 0 {
            text.push_str(&format!(" ({} lap(s))", r.gap.laps));
        }
        if let Some(t) = r.gap.trend_s_per_lap {
            text.push_str(&format!(", {t:+.2}s/lap"));
        }
        Some((
            EventKind::Rival {
                car_idx: r.car.idx,
                number: r.car.number.clone(),
                driver: r.car.driver.clone(),
                gap_s,
                laps: r.gap.laps,
                trend_s_per_lap: r.gap.trend_s_per_lap,
                last_lap_delta_s: r.gap.last_lap_delta_s,
                place: r.place,
            },
            text,
        ))
    }

    fn sample_gaps(&mut self, frame: &Frame, lap: i32) {
        let Some(player) = frame.player_car() else {
            return;
        };
        let Some(pg) = player.gap_to_leader_s else {
            return;
        };
        for car in &frame.cars {
            if car.idx == player.idx {
                continue;
            }
            if let Some(cg) = car.gap_to_leader_s {
                let tr = self.cars.entry(car.idx).or_default();
                if tr.gap_samples.len() == MAX_GAP_SAMPLES {
                    tr.gap_samples.pop_front();
                }
                tr.gap_samples.push_back((lap, pg - cg));
            }
        }
    }

    fn detect_player_events(&mut self, frame: &Frame) {
        let t = frame.session.time_s;
        let ts = frame.timestamp_ms;
        if let Some(car) = frame.player_car() {
            let multi_class = is_multi_class(frame);
            let pos = if multi_class {
                car.class_position
            } else {
                car.position
            };
            let dir = match (self.prev_position, pos) {
                (Some(prev), Some(now)) => match now.cmp(&prev) {
                    std::cmp::Ordering::Less => Some((prev, now, "gained")),
                    std::cmp::Ordering::Greater => Some((prev, now, "lost")),
                    std::cmp::Ordering::Equal => None,
                },
                _ => None,
            };
            if let Some((prev, now, dir)) = dir
                && frame.session.kind == SessionKind::Race
            {
                self.events.push(
                    t,
                    ts,
                    EventKind::PositionChanged {
                        from: prev,
                        to: now,
                    },
                    format!("{dir} position: P{prev} -> P{now}"),
                );
            }
            if pos.is_some() {
                self.prev_position = pos;
            }
            let off = car.surface == TrackSurface::OffTrack;
            if off
                && self.prev_off == Some(false)
                && self
                    .off_told_s
                    .is_none_or(|was| !(0.0..OFF_TRACK_AGAIN_S).contains(&(t - was)))
            {
                self.off_told_s = Some(t);
                let text = match car.lap {
                    Some(l) => format!("off track (lap {l})"),
                    None => "off track".into(),
                };
                self.events
                    .push(t, ts, EventKind::OffTrack { lap: car.lap }, text);
            }
            self.prev_off = Some(off);
        }
        if let Some(inc) = frame.player.as_ref().and_then(|p| p.incidents) {
            if let Some(prev) = self.prev_incidents
                && inc > prev
            {
                let limit = frame.session.incident_limit.filter(|l| *l > 0);
                self.events.push(
                    t,
                    ts,
                    EventKind::Incident {
                        added: inc - prev,
                        total: inc,
                        limit,
                    },
                    match limit {
                        Some(l) => format!("incident +{}x (total {}x of {l}x)", inc - prev, inc),
                        None => format!("incident +{}x (total {}x)", inc - prev, inc),
                    },
                );
            }
            self.prev_incidents = Some(inc);
        }
    }

    /// Drivers taking over, cars dropping out, the place behind the pace car.
    fn detect_field_events(&mut self, frame: &Frame) {
        let t = frame.session.time_s;
        let ts = frame.timestamp_ms;
        let player = frame.player_car_idx;
        let neighbours = self.neighbour_idxs(frame);
        let leader = class_leader(frame);
        let mut new = Vec::new();
        for car in &frame.cars {
            let Some(tr) = self.cars.get_mut(&car.idx) else {
                continue;
            };
            let is_player = Some(car.idx) == player;
            // A team's car keeps its team; a new car in an old slot does not.
            if let Some(from) = tr.driver.as_ref().filter(|d| **d != car.driver)
                && car.team.is_some()
                && car.team == tr.team
                && car.team.as_deref() != Some(from.as_str())
                && car.team.as_deref() != Some(car.driver.as_str())
                && (is_player || neighbours.contains(&car.idx))
            {
                new.push((
                    EventKind::DriverChanged {
                        car_idx: car.idx,
                        number: car.number.clone(),
                        from: from.clone(),
                        to: car.driver.clone(),
                        is_player,
                    },
                    format!("driver change #{}: {} -> {}", car.number, from, car.driver),
                ));
            }
            tr.driver = Some(car.driver.clone());
            tr.team.clone_from(&car.team);
            let out = car.extra.retired;
            if out == Some(true)
                && tr.out == Some(false)
                && (is_player || neighbours.contains(&car.idx) || leader == Some(car.idx))
            {
                let reason = car.extra.out_reason.clone().unwrap_or_else(|| "out".into());
                new.push((
                    EventKind::Retired {
                        car_idx: car.idx,
                        number: car.number.clone(),
                        driver: car.driver.clone(),
                        reason: reason.clone(),
                        is_player,
                    },
                    format!("out: #{} {} ({reason})", car.number, car.driver),
                ));
            }
            if out.is_some() {
                tr.out = out;
            }
            // Another car near the player, or the leader, on other tyres.
            let compound = car.extra.tyre_compound.clone();
            if let (Some(from), Some(to)) = (&tr.compound, &compound)
                && from != to
                && !is_player
                && (neighbours.contains(&car.idx) || leader == Some(car.idx))
            {
                new.push((
                    EventKind::TyreChange {
                        car_idx: car.idx,
                        number: car.number.clone(),
                        driver: car.driver.clone(),
                        from: from.clone(),
                        to: to.clone(),
                        is_leader: leader == Some(car.idx),
                    },
                    format!("tyres #{} {}: {from} -> {to}", car.number, car.driver),
                ));
            }
            if compound.is_some() {
                tr.compound = compound;
            }
        }
        new.extend(self.new_leader(frame, leader));
        if let Some(me) = frame.player_car() {
            for flag in me
                .extra
                .pace_flags
                .iter()
                .filter(|f| !self.prev_pace.contains(f))
            {
                new.push((
                    EventKind::Pace { flag: flag.clone() },
                    format!("pace: {flag}"),
                ));
            }
            self.prev_pace = me.extra.pace_flags.clone();
        }
        for (kind, text) in new {
            self.events.push(t, ts, kind, text);
        }
    }

    /// On the way into the pits with the limiter off: told once a lap, near
    /// where cars enter (as learnt on this track). Into the pits: the box
    /// called for this lap, a stop the game has planned, or a penalty served
    /// in the pit lane (a drive-through, a stop and go).
    fn limiter_reminder(&mut self, frame: &Frame) -> Option<(EventKind, String)> {
        let car = frame.player_car()?;
        let p = frame.player.as_ref()?;
        let lap = car.lap?;
        let going_in = self.box_told == Some(lap)
            || p.car.pit.planned.is_some()
            || p.car.pit.penalty.as_ref().is_some_and(|pen| {
                matches!(pen.kind, PenaltyKind::DriveThrough | PenaltyKind::StopGo)
            });
        let to_pit = (self.pit_entry(frame)? - car.lap_dist_pct?).rem_euclid(1.0);
        if !going_in
            || car.on_pit_road
            || !p.on_track
            || p.car.warnings.contains(&Warning::PitLimiter)
            || to_pit > LIMITER_REMIND + 1e-9
            || self.limiter_told == Some(lap)
        {
            return None;
        }
        self.limiter_told = Some(lap);
        let pct = to_pit * 100.0;
        Some((
            EventKind::PitLimiterOff { to_pit_pct: pct },
            format!("pit limiter off, {pct:.1}% of the lap to the pit entry"),
        ))
    }

    /// A new leader of the player's class in a race, once it has led for a
    /// few seconds; the first one seen is no news.
    fn new_leader(&mut self, frame: &Frame, leader: Option<usize>) -> Option<(EventKind, String)> {
        let s = &frame.session;
        let l =
            leader.filter(|_| s.kind == SessionKind::Race && s.phase == SessionPhase::Racing)?;
        let t = s.time_s;
        let since = match self.leader_seen {
            Some((i, since)) if i == l && since <= t => since,
            _ => t,
        };
        self.leader_seen = Some((l, since));
        if t - since < LEADER_HOLD_S || self.leader_told == Some(l) {
            return None;
        }
        let first = self.leader_told.replace(l).is_none();
        let car = frame.car(l).filter(|_| !first)?;
        let is_player = Some(l) == frame.player_car_idx;
        Some((
            EventKind::LeaderChanged {
                car_idx: l,
                number: car.number.clone(),
                driver: car.driver.clone(),
                is_player,
                class_name: car.class_name.clone().filter(|_| is_multi_class(frame)),
            },
            format!("new leader: #{} {}", car.number, car.driver),
        ))
    }

    /// A car that stands on the track ahead of the player, once per stop.
    fn detect_stopped(&mut self, frame: &Frame) {
        let length = frame.session.track.as_ref().and_then(|t| t.length_m);
        let me = frame.player_car().and_then(|p| {
            let speed = frame.player.as_ref()?.speed_mps?;
            (speed >= PLAYER_MOVING_MPS && !p.on_pit_road && p.surface == TrackSurface::OnTrack)
                .then_some((p.idx, p.lap_dist_pct?))
        });
        let racing = frame.session.phase == SessionPhase::Racing;
        let t = frame.session.time_s;
        let self_reference = self.reference_lap(frame);
        let bends = frame
            .session
            .track
            .as_ref()
            .and_then(crate::tracks::of_track);
        let corner = |at: Option<f64>| {
            let (b, at) = (bends?, at?);
            crate::tracks::name_at(b, at)
                .map(str::to_string)
                .or_else(|| crate::tracks::names_in(b, at, at))
        };
        let mut told = Vec::new();
        let mut trouble_told = Vec::new();
        for car in &frame.cars {
            let Some(tr) = self.cars.get_mut(&car.idx) else {
                continue;
            };
            let on_track = matches!(car.surface, TrackSurface::OnTrack | TrackSurface::OffTrack)
                && !car.on_pit_road;
            match car.extra.speed_mps {
                Some(v) if on_track && v < STOPPED_MPS => {
                    tr.stopped_since.get_or_insert(t);
                }
                Some(v) if on_track && v < MOVING_MPS => {}
                _ => {
                    tr.stopped_since = None;
                    tr.stop_told = false;
                }
            }
            // Off the track, or crawling on it, without standing.
            let lap_speed = length
                .zip(self_reference)
                .map(|(l, r)| l / r)
                .filter(|v| *v > 0.0);
            let trouble = match car.extra.speed_mps {
                _ if car.on_pit_road || tr.stopped_since.is_some() => None,
                Some(v) if v < STOPPED_MPS => None,
                _ if car.surface == TrackSurface::OffTrack => Some("off_track"),
                Some(v)
                    if car.surface == TrackSurface::OnTrack
                        && lap_speed.is_some_and(|l| v < CRAWLING * l) =>
                {
                    Some("slow")
                }
                _ => None,
            };
            match (trouble, tr.trouble_since) {
                (Some(k), Some((was, _))) if k == was => {}
                (Some(k), _) => tr.trouble_since = Some((k, t)),
                (None, _) => {
                    tr.trouble_since = None;
                    tr.trouble_told = false;
                }
            }
            if let (Some((kind, since)), Some((me, pct)), Some(length), Some(at)) =
                (tr.trouble_since, me, length, car.lap_dist_pct)
            {
                let ahead_m = wrap_half(at - pct) * length;
                if racing
                    && car.idx != me
                    && !tr.trouble_told
                    && t - since >= TROUBLE_S
                    && (0.0..=STOPPED_AHEAD_M).contains(&ahead_m)
                {
                    tr.trouble_told = true;
                    trouble_told.push((car, kind, ahead_m));
                }
            }
            let (Some(since), Some((me, pct)), Some(length), Some(at)) =
                (tr.stopped_since, me, length, car.lap_dist_pct)
            else {
                continue;
            };
            let ahead_m = wrap_half(at - pct) * length;
            if racing
                && car.idx != me
                && !tr.stop_told
                && t - since >= STOPPED_S
                && (0.0..=STOPPED_AHEAD_M).contains(&ahead_m)
            {
                tr.stop_told = true;
                told.push((car, ahead_m));
            }
        }
        for (car, kind, ahead_m) in trouble_told {
            let corner = corner(car.lap_dist_pct);
            let what = if kind == "slow" { "slow" } else { "off track" };
            let at = corner
                .as_ref()
                .map(|c| format!(" at {c}"))
                .unwrap_or_default();
            let text = format!(
                "car {what} {ahead_m:.0} m ahead{at}: #{} {}",
                car.number, car.driver
            );
            self.events.push(
                t,
                frame.timestamp_ms,
                EventKind::IncidentAhead {
                    car_idx: car.idx,
                    number: car.number.clone(),
                    driver: car.driver.clone(),
                    kind: kind.into(),
                    ahead_m: (ahead_m * 10.0).round() / 10.0,
                    corner,
                },
                text,
            );
        }
        for (car, ahead_m) in told {
            let text = format!(
                "car stopped {:.0} m ahead: #{} {}",
                ahead_m, car.number, car.driver
            );
            self.events.push(
                t,
                frame.timestamp_ms,
                EventKind::StoppedAhead {
                    car_idx: car.idx,
                    number: car.number.clone(),
                    driver: car.driver.clone(),
                    ahead_m: (ahead_m * 10.0).round() / 10.0,
                },
                text,
            );
        }
    }

    /// Cars directly ahead/behind (±2 positions) of the player in scope.
    fn neighbour_idxs(&self, frame: &Frame) -> Vec<usize> {
        let Some(player) = frame.player_car() else {
            return Vec::new();
        };
        let multi = is_multi_class(frame);
        let ppos = if multi {
            player.class_position
        } else {
            player.position
        };
        let Some(ppos) = ppos else { return Vec::new() };
        frame
            .cars
            .iter()
            .filter(|c| c.idx != player.idx && (!multi || c.class_id == player.class_id))
            .filter(|c| {
                let pos = if multi { c.class_position } else { c.position };
                pos.is_some_and(|p| p.abs_diff(ppos) <= 2)
            })
            .map(|c| c.idx)
            .collect()
    }

    // ---------------------------------------------------------------------
    // Derived queries
    // ---------------------------------------------------------------------

    pub fn meta(&self) -> Meta {
        Meta {
            game: self.game.clone(),
            source: self.source,
            connected: self.connected,
            age_ms: self.ingested_at_ms.map(|t| (now_ms() - t).max(0)),
            history: self.source != SourceKind::Oneshot,
            session_time_s: self.frame.as_ref().map(|f| f.session.time_s),
            capabilities: self.capabilities,
        }
    }

    /// Stops this session and the lap of the last, however many laps ago.
    pub(crate) fn car_stops(&self, idx: usize) -> (u32, Option<i32>) {
        self.cars
            .get(&idx)
            .map_or((0, None), |t| (t.stops, t.last_stop_lap))
    }

    pub(crate) fn car_laps(&self, idx: usize) -> Vec<LapRecord> {
        self.cars
            .get(&idx)
            .map(|t| t.laps.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub(crate) fn avg_clean_lap(&self, idx: usize) -> Option<f64> {
        self.cars
            .get(&idx)
            .and_then(|t| t.avg_clean_lap(PACE_LAPS_WINDOW))
    }

    /// Best estimate of the player's current lap time.
    pub(crate) fn reference_lap(&self, frame: &Frame) -> Option<f64> {
        let car = frame.player_car()?;
        self.avg_clean_lap(car.idx)
            .or(positive(car.last_lap_s))
            .or(positive(car.best_lap_s))
            .or(positive(car.est_lap_s))
    }

    pub(crate) fn session_summary(&self, frame: &Frame) -> SessionSummary {
        SessionSummary {
            kind: frame.session.kind,
            phase: frame.session.phase,
            track: track_name(frame),
            lap: frame.player_car().and_then(|c| c.lap),
            laps_total: frame.session.laps_total,
            laps_remaining: frame.session.laps_remaining,
            time_remaining_s: frame.session.time_remaining_s,
            flags: frame.session.flags.clone(),
            pace_mode: frame.session.pace_mode.clone(),
            incident_limit: frame.session.incident_limit,
            cautions: frame.session.cautions,
            caution_laps: frame.session.caution_laps,
            sof: crate::rating::class_sof(frame),
        }
    }

    /// Metres along the track to the nearest car standing ahead on it.
    pub(crate) fn stopped_ahead_m(&self, frame: &Frame) -> Option<f64> {
        let me = frame.player_car()?;
        let (pct, length) = (me.lap_dist_pct?, frame.session.track.as_ref()?.length_m?);
        frame
            .cars
            .iter()
            .filter(|c| c.idx != me.idx && !c.on_pit_road)
            .filter(|c| matches!(c.surface, TrackSurface::OnTrack | TrackSurface::OffTrack))
            .filter(|c| c.extra.speed_mps.is_some_and(|v| v < STOPPED_MPS))
            .filter_map(|c| Some(wrap_half(c.lap_dist_pct? - pct) * length))
            .filter(|m| *m >= 0.0)
            .min_by(f64::total_cmp)
    }

    /// Metres along pit road to the player's pit box; negative just past it.
    pub(crate) fn to_stall_m(frame: &Frame) -> Option<f64> {
        let car = frame.player_car().filter(|c| c.on_pit_road)?;
        let stall = frame.player.as_ref()?.car.pit.stall_pct?;
        let length = frame.session.track.as_ref()?.length_m?;
        // Pit road can be most of the lap ahead of the box, never behind it.
        let ahead = (stall - car.lap_dist_pct?).rem_euclid(1.0) * length;
        Some(if ahead >= length - STALL_PASSED_M {
            ahead - length
        } else {
            ahead
        })
    }

    pub(crate) fn player_summary(&self, frame: &Frame) -> Option<PlayerSummary> {
        let car = frame.player_car()?;
        let p = frame.player.clone().unwrap_or_default();
        Some(PlayerSummary {
            car: car_ref(car),
            cars_total: frame.cars.len(),
            cars_in_class: frame
                .cars
                .iter()
                .filter(|c| c.class_id == car.class_id)
                .count(),
            last_lap_s: positive(car.last_lap_s),
            best_lap_s: positive(car.best_lap_s).or(self.best_lap_s),
            avg_lap_s: self.avg_clean_lap(car.idx),
            incidents: p.incidents,
            on_pit_road: car.on_pit_road,
            on_track: p.on_track,
            live_position: self.live_position(frame),
            lap_pct: car.lap_dist_pct.filter(|p| (0.0..=1.0).contains(p)),
            corner_now: frame
                .session
                .track
                .as_ref()
                .and_then(crate::tracks::of_track)
                .zip(car.lap_dist_pct)
                .and_then(|(b, at)| crate::tracks::name_at(b, at))
                .map(String::from),
            corner_before: frame
                .session
                .track
                .as_ref()
                .and_then(crate::tracks::of_track)
                .zip(car.lap_dist_pct)
                .and_then(|(b, at)| crate::tracks::last_before(b, at))
                .map(String::from),
            rating: car.rating.filter(|r| *r > 0),
            license: car.extra.license.clone(),
            rating_change: crate::rating::estimate(frame),
            grid_position: if is_multi_class(frame) {
                car.extra.grid_class_position
            } else {
                car.extra.grid_position
            },
            to_stall_m: Self::to_stall_m(frame).map(|m| m.round()),
            pace_line: car.extra.pace_line,
            pace_row: car.extra.pace_row,
            pace_flags: car.extra.pace_flags.clone(),
        })
    }

    pub(crate) fn gap_between(
        &self,
        frame: &Frame,
        player: &CarState,
        other: &CarState,
    ) -> GapInfo {
        let progress = |c: &CarState| {
            c.laps_completed
                .map(|l| l as f64 + c.lap_dist_pct.unwrap_or(0.0))
        };
        let ahead_by_progress = match (progress(other), progress(player)) {
            (Some(o), Some(p)) => Some(o - p),
            _ => None,
        };
        let laps = ahead_by_progress
            .map(|d| d.abs().floor() as i32)
            .unwrap_or(0);

        let (gap_s, mode) = if frame.session.kind == SessionKind::Race {
            match (player.gap_to_leader_s, other.gap_to_leader_s) {
                (Some(pg), Some(og)) if pg >= 0.0 && og >= 0.0 => {
                    (Some((pg - og).abs()), GapMode::RaceTime)
                }
                _ => (
                    ahead_by_progress
                        .zip(self.reference_lap(frame))
                        .map(|(d, lap)| d.abs() * lap),
                    GapMode::TrackProgress,
                ),
            }
        } else {
            (
                positive(player.best_lap_s)
                    .zip(positive(other.best_lap_s))
                    .map(|(p, o)| (p - o).abs()),
                GapMode::BestLap,
            )
        };

        // Gap trend from samples taken at the line (seconds `other` is ahead).
        let trend_s_per_lap = self.cars.get(&other.idx).and_then(|t| {
            // A stop of either car is no change of pace: only the samples
            // since the lap on which the later stop was over.
            let mine = self.cars.get(&player.idx);
            let stop_over = |c: &CarTracker| {
                c.laps
                    .iter()
                    .filter(|l| l.pit)
                    .map(|l| l.session_time_s)
                    .max_by(f64::total_cmp)
            };
            let since = match [mine, Some(t)]
                .into_iter()
                .flatten()
                .filter_map(stop_over)
                .max_by(f64::total_cmp)
            {
                Some(end) => Some(mine?.laps.iter().find(|l| l.session_time_s >= end)?.lap),
                None => None,
            };
            let s: Vec<&(i32, f64)> = t
                .gap_samples
                .iter()
                .rev()
                .take_while(|g| since.is_none_or(|lap| g.0 >= lap))
                .take(TREND_LAPS_WINDOW + 1)
                .collect();
            let (newest, oldest) = (s.first()?, s.last()?);
            let dl = newest.0 - oldest.0;
            if dl <= 0 {
                return None;
            }
            // Magnitude change: positive = gap growing.
            Some((newest.1.abs() - oldest.1.abs()) / dl as f64)
        });

        // As it is now, where the two are racing each other on track.
        let live = ahead_by_progress
            .filter(|d| frame.session.kind == SessionKind::Race && d.abs() < 1.0)
            .and_then(|d| {
                let (a, b) = if d >= 0.0 {
                    (other.idx, player.idx)
                } else {
                    (player.idx, other.idx)
                };
                let (gap, change) = self.timing.gap(a, b)?;
                Some((gap, change, d >= 0.0))
            });

        let their_last = positive(other.last_lap_s);
        GapInfo {
            car: car_ref(other),
            gap_s,
            laps,
            mode,
            trend_s_per_lap,
            their_last_lap_s: their_last,
            last_lap_delta_s: their_last
                .zip(positive(player.last_lap_s))
                .map(|(o, p)| o - p),
            on_pit_road: other.on_pit_road,
            live_s: live.map(|l| l.0),
            live_change_s: live.and_then(|l| l.1),
            live_ahead: live.map(|l| l.2),
            p2p_left: other.extra.p2p_count,
            p2p_active: other.extra.p2p_active,
        }
    }

    /// The cars of the player's class as they run on track now; races only.
    /// Official places change at the line, these at once.
    fn running_order<'a>(&self, frame: &'a Frame) -> Vec<&'a CarState> {
        let Some(player) = frame.player_car() else {
            return Vec::new();
        };
        if frame.session.kind != SessionKind::Race || frame.session.phase != SessionPhase::Racing {
            return Vec::new();
        }
        let progress = |c: &CarState| {
            c.laps_completed
                .map(f64::from)
                .zip(c.lap_dist_pct)
                .map(|(l, p)| l + p)
        };
        let mut cars: Vec<(f64, &CarState)> = frame
            .cars
            .iter()
            .filter(|c| c.class_id == player.class_id)
            .filter_map(|c| Some((progress(c)?, c)))
            .collect();
        cars.sort_by(|a, b| b.0.total_cmp(&a.0));
        cars.into_iter().map(|(_, c)| c).collect()
    }

    /// The player's place as the cars run now.
    pub(crate) fn live_position(&self, frame: &Frame) -> Option<u32> {
        let i = frame.player_car_idx?;
        let at = self.running_order(frame).iter().position(|c| c.idx == i)?;
        Some(at as u32 + 1)
    }

    /// The car so many places ahead (negative) or behind as they run now.
    pub(crate) fn running(&self, frame: &Frame, offset: i32) -> Option<GapInfo> {
        let player = frame.player_car()?;
        let order = self.running_order(frame);
        let at = order.iter().position(|c| c.idx == player.idx)? as i32 + offset;
        let other = order.get(usize::try_from(at).ok()?)?;
        Some(self.gap_between(frame, player, other))
    }

    /// Car one position ahead/behind the player (class scope in multi-class).
    pub(crate) fn adjacent(&self, frame: &Frame, offset: i32) -> Option<GapInfo> {
        let player = frame.player_car()?;
        let multi = is_multi_class(frame);
        let pos_of = |c: &CarState| if multi { c.class_position } else { c.position };
        let ppos = pos_of(player)? as i32;
        let target = ppos + offset;
        if target < 1 {
            return None;
        }
        let other = frame
            .cars
            .iter()
            .filter(|c| !multi || c.class_id == player.class_id)
            .find(|c| pos_of(c) == Some(target as u32))?;
        Some(self.gap_between(frame, player, other))
    }

    /// The leader of the class, unless it is the player or the car ahead.
    pub(crate) fn leader(&self, frame: &Frame) -> Option<GapInfo> {
        let player = frame.player_car()?;
        let multi = is_multi_class(frame);
        let pos_of = |c: &CarState| if multi { c.class_position } else { c.position };
        if pos_of(player)? <= 2 {
            return None;
        }
        let first = frame
            .cars
            .iter()
            .filter(|c| !multi || c.class_id == player.class_id)
            .find(|c| pos_of(c) == Some(1))?;
        Some(self.gap_between(frame, player, first))
    }

    pub(crate) fn nearby(&self, frame: &Frame, window_s: Option<f64>) -> Vec<RelativeCar> {
        let Some(player) = frame.player_car() else {
            return Vec::new();
        };
        let (Some(ppct), Some(reference)) = (player.lap_dist_pct, self.reference_lap(frame)) else {
            return Vec::new();
        };
        let window = window_s.unwrap_or(NEARBY_WINDOW_S);
        let pprog = player.laps_completed.map(|l| l as f64 + ppct);
        let mut out: Vec<RelativeCar> = frame
            .cars
            .iter()
            .filter(|c| c.idx != player.idx && c.surface != vr_core::TrackSurface::NotInWorld)
            .filter(|c| !c.on_pit_road || player.on_pit_road)
            .filter_map(|c| {
                let pct = c.lap_dist_pct?;
                let d = wrap_half(pct - ppct);
                let rel_s = d * reference;
                if rel_s.abs() > window {
                    return None;
                }
                let lap_diff = match (c.laps_completed.map(|l| l as f64 + pct), pprog) {
                    (Some(cp), Some(pp)) => (cp - pp - d).round() as i32,
                    _ => 0,
                };
                Some(RelativeCar {
                    car: car_ref(c),
                    rel_s,
                    same_class: c.class_id == player.class_id,
                    lap_diff,
                })
            })
            .collect();
        out.sort_by(|a, b| a.rel_s.abs().total_cmp(&b.rel_s.abs()));
        out
    }

    /// Metres along the track to the next car ahead and behind, whoever they
    /// are. From the middle of one car to that of the other.
    pub(crate) fn near_m(&self, frame: &Frame) -> (Option<f64>, Option<f64>) {
        let length = frame.session.track.as_ref().and_then(|t| t.length_m);
        let at = frame
            .player_car()
            .and_then(|p| Some((p, p.lap_dist_pct?, length?)));
        let Some((player, pct, length)) = at else {
            return (None, None);
        };
        let all = frame
            .cars
            .iter()
            .filter(|c| c.idx != player.idx && c.surface != vr_core::TrackSurface::NotInWorld)
            .filter(|c| !c.on_pit_road || player.on_pit_road)
            .filter_map(|c| Some(wrap_half(c.lap_dist_pct? - pct) * length));
        all.fold((None, None), |(ahead, behind), m| {
            let nearer = |was: Option<f64>| Some(was.map_or(m.abs(), |w: f64| w.min(m.abs())));
            if m >= 0.0 {
                (nearer(ahead), behind)
            } else {
                (ahead, nearer(behind))
            }
        })
    }

    pub(crate) fn fuel_info(&self, frame: &Frame) -> Option<FuelInfo> {
        let p = frame.player.as_ref()?;
        let car = frame.player_car();
        let fuel = p.fuel_l;
        let samples: Vec<f64> = car
            .and_then(|c| self.cars.get(&c.idx))
            .map(|t| {
                t.laps
                    .iter()
                    .rev()
                    .filter(|l| !l.pit && !l.caution)
                    .filter_map(|l| positive(l.fuel_used_l))
                    .take(FUEL_LAPS_WINDOW)
                    .collect()
            })
            .unwrap_or_default();
        let reference = self.reference_lap(frame);

        let (per_lap, basis) = match mean(&samples) {
            Some(m) => (Some(m), FuelBasis::History),
            // In the pits or crawling, the instant value says nothing.
            None => match (
                positive(p.fuel_use_lph).filter(|_| {
                    !car.is_some_and(|c| c.on_pit_road)
                        && p.speed_mps.is_none_or(|v| v >= MIN_INSTANT_SPEED_MPS)
                }),
                reference,
            ) {
                (Some(lph), Some(lap)) => (Some(lph * lap / 3600.0), FuelBasis::Instant),
                _ => (None, FuelBasis::None),
            },
        };

        let laps_of_fuel = fuel.zip(per_lap).map(|(f, pl)| f / pl);
        let pct = car.and_then(|c| c.lap_dist_pct).unwrap_or(0.0);
        let laps_to_finish = laps_to_finish(frame, pct, reference);
        let to_finish_l = laps_to_finish
            .zip(per_lap)
            .zip(fuel)
            .map(|((l, pl), f)| l * pl - f);
        let add_with_margin_l = to_finish_l
            .zip(per_lap)
            .map(|(n, pl)| (n + 0.5 * pl).max(0.0));
        let last_lap_on_fuel = car
            .and_then(|c| c.laps_completed)
            .zip(laps_of_fuel)
            .map(|(done, lf)| done + (pct + lf).floor() as i32);
        let capacity = p.fuel_capacity_l.filter(|c| *c > 0.0);
        // Each stop fills the tank; without its size, one stop is assumed.
        let stops_needed = to_finish_l.map(|short| match capacity {
            _ if short <= 0.0 => 0,
            Some(c) => (short / c - 1e-9).ceil().max(1.0) as u32,
            None => 1,
        });
        let save_target_l = match (stops_needed, fuel, laps_to_finish) {
            (Some(n @ 1..), Some(f), Some(l)) if l > 0.0 => {
                Some((f + f64::from(n - 1) * capacity.unwrap_or(0.0)) / l)
            }
            _ => None,
        };

        Some(FuelInfo {
            fuel_l: fuel,
            capacity_l: p.fuel_capacity_l,
            per_lap_l: per_lap,
            basis,
            laps_sampled: samples.len(),
            laps_of_fuel,
            laps_to_finish,
            to_finish_l,
            add_with_margin_l,
            last_lap_on_fuel,
            stops_needed,
            save_target_l,
        })
    }
}

/// Laps (fractional, from the current position) the player still has to drive.
fn laps_to_finish(frame: &Frame, pct: f64, reference: Option<f64>) -> Option<f64> {
    if frame.session.phase == SessionPhase::Checkered
        || frame.session.phase == SessionPhase::CoolDown
    {
        return Some(0.0);
    }
    if let Some(n) = frame
        .session
        .laps_remaining
        .filter(|n| (0..10_000).contains(n))
    {
        // The game counts the lap in progress as remaining.
        return Some(((n as f64) - pct).max(0.0));
    }
    let remain = frame
        .session
        .time_remaining_s
        .filter(|t| *t >= 0.0 && *t < 7.0 * 24.0 * 3600.0)?;
    let lap = reference?;
    // Timed race: the lap in progress when the clock hits zero is also driven.
    Some((pct + remain / lap).ceil() - pct)
}

/// The leader of the player's class.
fn class_leader(frame: &Frame) -> Option<usize> {
    let class = frame.player_car()?.class_id;
    frame
        .cars
        .iter()
        .find(|c| c.class_id == class && c.class_position == Some(1))
        .map(|c| c.idx)
}

pub(crate) fn is_multi_class(frame: &Frame) -> bool {
    let mut ids = frame.cars.iter().filter_map(|c| c.class_id);
    match ids.next() {
        Some(first) => ids.any(|i| i != first),
        None => false,
    }
}

pub(crate) fn car_ref(c: &CarState) -> CarRef {
    CarRef {
        idx: c.idx,
        number: c.number.clone(),
        driver: c.driver.clone(),
        class_name: c.class_name.clone(),
        position: c.position,
        class_position: c.class_position,
    }
}

pub(crate) fn flag_label(f: Flag) -> &'static str {
    match f {
        Flag::Green => "green",
        Flag::Yellow => "yellow",
        Flag::YellowWaving => "local yellow",
        Flag::Caution => "full course caution",
        Flag::Red => "red",
        Flag::Blue => "blue",
        Flag::White => "white",
        Flag::Checkered => "chequered",
        Flag::Black => "black",
        Flag::Repair => "meatball (repair)",
        Flag::Disqualify => "disqualify",
        Flag::Debris => "debris",
        Flag::OneLapToGreen => "one lap to green",
        Flag::SlowCar => "slow car",
        Flag::BlackWhite => "black and white (warning)",
        Flag::Halfway => "halfway",
        Flag::GreenHeld => "green held",
        Flag::TenToGo => "ten to go",
        Flag::FiveToGo => "five to go",
        Flag::StartReady => "start: ready",
        Flag::StartSet => "start: set",
        Flag::StartGo => "start: go",
    }
}

pub(crate) fn warning_label(w: Warning) -> &'static str {
    match w {
        Warning::WaterTemp => "water temperature",
        Warning::FuelPressure => "fuel pressure",
        Warning::OilPressure => "oil pressure",
        Warning::OilTemp => "oil temperature",
        Warning::Stalled => "engine stalled",
        Warning::PitLimiter => "pit limiter",
        Warning::RevLimiter => "rev limiter",
        Warning::Damage => "repairs needed",
        Warning::Engine => "engine warning",
        Warning::FlatTyre => "flat tyre",
        Warning::Clutch => "clutch overheating",
    }
}

pub(crate) fn kind_label(k: SessionKind) -> &'static str {
    match k {
        SessionKind::Practice => "practice",
        SessionKind::Qualify => "qualify",
        SessionKind::Warmup => "warmup",
        SessionKind::Race => "race",
        SessionKind::Other => "other",
    }
}

pub(crate) fn phase_label(p: SessionPhase) -> &'static str {
    match p {
        SessionPhase::Unknown => "unknown",
        SessionPhase::GetInCar => "get in car",
        SessionPhase::Warmup => "warmup",
        SessionPhase::ParadeLaps => "parade laps",
        SessionPhase::Racing => "racing",
        SessionPhase::Checkered => "chequered",
        SessionPhase::CoolDown => "cool down",
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_note_is_kept_and_given_back() {
        let mut st = super::RaceState::new(
            "synthetic",
            crate::report::SourceKind::Replay,
            vr_core::Capabilities::ALL,
        );
        let kind = crate::events::EventKind::Control {
            capability: "pit.clear".into(),
            done: true,
            detail: "cleared".into(),
        };
        let ev = st.note(kind.clone(), "told".into()).unwrap();
        assert_eq!((ev.kind, ev.text.as_str()), (kind, "told"));
        assert_eq!(st.event_log().last(1).pop().unwrap().text, "told");
    }

    #[test]
    fn stops_are_counted_for_the_session_beyond_the_laps_kept() {
        let lap = |n: i32, pit: bool| crate::report::LapRecord {
            lap: n,
            time_s: Some(90.0),
            fuel_used_l: None,
            pit,
            caution: false,
            position: None,
            session_time_s: 0.0,
            invalid: false,
        };
        let mut t = super::CarTracker::default();
        // In-lap and out-lap: one stop; then another on lap 5.
        for (n, pit) in [(1, false), (2, true), (3, true), (4, false), (5, true)] {
            t.push_lap(lap(n, pit));
        }
        assert_eq!((t.stops, t.last_stop_lap), (2, Some(5)));
        // Far more laps than are kept: the stops stay.
        for n in 6..=300 {
            t.push_lap(lap(n, false));
        }
        assert_eq!(t.laps.len(), super::MAX_LAPS_PER_CAR);
        assert!(t.laps.iter().all(|l| !l.pit));
        assert_eq!((t.stops, t.last_stop_lap), (2, Some(5)));
        let mut st = super::RaceState::new(
            "synthetic",
            crate::report::SourceKind::Replay,
            vr_core::Capabilities::ALL,
        );
        assert_eq!(st.car_stops(7), (0, None));
        st.cars.insert(7, t);
        assert_eq!(st.car_stops(7), (2, Some(5)));
    }

    use super::*;

    #[test]
    fn a_box_holds_until_the_lap_is_done_or_the_plan_changes() {
        use BoxTurn::*;
        assert_eq!(
            box_called(&[StrategyCall::CheapStop, StrategyCall::BoxThisLap { lap: 8 }]),
            Some(8)
        );
        assert_eq!(box_called(&[StrategyCall::CheapStop]), None);
        assert_eq!(box_turn(8, Some(8), false, false, None), Keep);
        // The lap went by, or the car is in.
        assert_eq!(box_turn(8, Some(9), false, false, None), Forget);
        assert_eq!(box_turn(8, None, false, false, None), Forget);
        assert_eq!(box_turn(8, Some(8), true, false, None), Forget);
        assert_eq!(box_turn(8, Some(8), false, true, None), Forget);
        // Another plan: the next stop after this lap.
        assert_eq!(
            box_turn(8, Some(8), false, false, Some(&[8, 12])),
            StayOut(Some(12))
        );
        assert_eq!(
            box_turn(8, Some(8), false, false, Some(&[3, 8])),
            StayOut(None)
        );
        assert_eq!(box_turn(8, Some(8), false, false, Some(&[])), StayOut(None));
    }

    #[test]
    fn pit_road_entries_are_kept_for_their_track() {
        let mut kept = (None, VecDeque::new());
        let spa = || Some("spa".to_string());
        remember_entries(&mut kept, spa(), &[0.9, 0.91]);
        remember_entries(&mut kept, spa(), &[0.92]);
        assert_eq!(kept.1, [0.9, 0.91, 0.92]);
        // The latest 15.
        let many: Vec<f64> = (0..16).map(|i| f64::from(i) / 100.0).collect();
        remember_entries(&mut kept, spa(), &many);
        assert_eq!(kept.1.len(), PIT_ENTRIES);
        assert_eq!((kept.1[0], kept.1[14]), (0.01, 0.15));
        // Another track: what was seen is of no use.
        remember_entries(&mut kept, Some("monza".into()), &[0.5]);
        assert_eq!((kept.0.as_deref(), kept.1.len()), (Some("monza"), 1));
    }

    #[test]
    fn parts_of_the_lap_across_the_line() {
        assert!((lap_step(0.98, 0.01) - 0.03).abs() < 1e-9);
        assert!((lap_step(0.01, 0.98) + 0.03).abs() < 1e-9);
        assert!((lap_step(0.2, 0.25) - 0.05).abs() < 1e-9);
        // A hundredth of a lap in a frame is put there, not driven.
        assert!(driven(0.0, 0.0099));
        assert!(!driven(0.0, 0.01));
        assert!(!driven(0.0, -0.01));
        // Half a lap either way is half a lap back.
        assert_eq!(lap_step(0.0, 0.5), -0.5);
        assert_eq!(lap_step(0.25, 0.5), 0.25);
        let of = |v: &[f64]| circular_median(&v.iter().copied().collect());
        assert_eq!(of(&[]), None);
        assert_eq!(of(&[0.4]), Some(0.4));
        // Entries on both sides of the line: the middle is not half a lap away.
        let m = of(&[0.99, 0.01, 0.98]).unwrap();
        assert!((m - 0.99).abs() < 1e-9, "{m}");
        let m = of(&[0.99, 0.01]).unwrap();
        assert!(m.abs() < 1e-9 || (m - 1.0).abs() < 1e-9, "{m}");
        let m = of(&[0.5, 0.52, 0.9, 0.51]).unwrap();
        assert!((m - 0.515).abs() < 1e-9, "{m}");
    }
}
