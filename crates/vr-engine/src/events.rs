use std::collections::VecDeque;

use serde::{Deserialize, Serialize};
use vr_core::{Flag, SessionKind, SessionPhase};

use crate::strategy::StrategyCall;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// Monotonic sequence number; pass the last seen value as `since` to page.
    pub seq: u64,
    pub session_time_s: f64,
    pub timestamp_ms: i64,
    #[serde(flatten)]
    pub kind: EventKind,
    /// Short human readable description.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EventKind {
    SessionChanged {
        session_num: i32,
        kind: SessionKind,
    },
    PhaseChanged {
        from: SessionPhase,
        to: SessionPhase,
    },
    FlagRaised {
        flag: Flag,
    },
    FlagCleared {
        flag: Flag,
    },
    PositionChanged {
        from: u32,
        to: u32,
    },
    LapCompleted {
        lap: i32,
        time_s: Option<f64>,
        position: Option<u32>,
    },
    PersonalBest {
        lap: i32,
        time_s: f64,
    },
    PitEntry {
        car_idx: usize,
        number: String,
        driver: String,
        is_player: bool,
        /// The leader of the player's class (told even when not near).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        is_leader: bool,
    },
    PitExit {
        car_idx: usize,
        number: String,
        driver: String,
        is_player: bool,
    },
    Incident {
        added: i32,
        total: i32,
        /// The points at which the driver is out, where the session has one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<i32>,
    },
    /// The fuel lasts for about this many more laps, and not to the finish.
    FuelLow {
        laps: f64,
    },
    /// The fuel at half distance (or half time) of a race, told once: `ok`
    /// (it reaches the finish with half a lap or more spare), `tight` (it
    /// reaches with less), `save` (short, but at `target_per_lap_l`, at most
    /// a tenth less than now, it needs one stop fewer), `stop` (`stops` for
    /// fuel are needed whatever). `to_finish_l` as in `vr fuel`: positive is
    /// short.
    FuelCheck {
        state: String,
        per_lap_l: f64,
        to_finish_l: f64,
        stops: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target_per_lap_l: Option<f64>,
    },
    /// The track got wetter or drier.
    WeatherChanged {
        from: String,
        to: String,
    },
    /// The car needs repairs, or runs too hot or short of pressure.
    Damage {
        warning: vr_core::Warning,
    },
    /// A part of the player's car hurt past a level: `minor` (15 %),
    /// `major` (40 %), `destroyed` (90 %), once a level, after the damage
    /// stood still for a second. `part` is the worst; `also` the others
    /// that got worse with it.
    PartDamage {
        part: String,
        level: String,
        /// Percent.
        pct: f64,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        also: Vec<String>,
    },
    /// The stops: something to act on.
    Strategy {
        advice: StrategyCall,
    },
    /// The driver changed an in-car setting.
    Adjustment {
        control: String,
        from: f64,
        to: f64,
    },
    /// The player's car left the track.
    OffTrack {
        lap: Option<i32>,
    },
    /// A car stands on the track ahead of the player.
    StoppedAhead {
        car_idx: usize,
        number: String,
        driver: String,
        /// Metres along the track.
        ahead_m: f64,
    },
    /// A car ahead of the player in trouble without standing: `off_track`,
    /// or `slow` (under 30 % of the lap's average speed), for a second,
    /// within 600 m; with the corner's name where the track is known.
    IncidentAhead {
        car_idx: usize,
        number: String,
        driver: String,
        kind: String,
        /// Metres along the track.
        ahead_m: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        corner: Option<String>,
    },
    /// Another driver took over a car of a team.
    DriverChanged {
        car_idx: usize,
        number: String,
        from: String,
        to: String,
        is_player: bool,
    },
    /// The player was given a place behind the pace car: `free pass`,
    /// `waved around`, `end of line`.
    Pace {
        flag: String,
    },
    /// Behind the pace car (formation laps or a caution), where the game
    /// gives the lines: the player's line (1 inside) of how many, the row
    /// (1 at the front), and the car to follow in the line (none: the pace
    /// car). Told when it changes and has held for two seconds.
    PaceOrder {
        line: i32,
        row: i32,
        lines: i32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        car_idx: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        number: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        driver: Option<String>,
    },
    /// A car near the player, or the leader of the class, came out on other
    /// tyres (`from`, `to`: the game's names for them).
    TyreChange {
        car_idx: usize,
        number: String,
        driver: String,
        from: String,
        to: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        is_leader: bool,
    },
    /// Another car leads the player's class in a race, for five seconds;
    /// `class_name` in a race of several classes.
    LeaderChanged {
        car_idx: usize,
        number: String,
        driver: String,
        is_player: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        class_name: Option<String>,
    },
    /// A car near the player, or the leader of the class, is out.
    Retired {
        car_idx: usize,
        number: String,
        driver: String,
        reason: String,
        is_player: bool,
    },
    /// A new fastest lap of a class, by anyone.
    FastestLap {
        car_idx: usize,
        number: String,
        driver: String,
        time_s: f64,
        is_player: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        class_name: Option<String>,
    },
    /// The player was given time.
    Penalty {
        added_s: f64,
        total_s: f64,
    },
    /// A penalty the player has to serve (`kind`: `drive_through`,
    /// `stop_go`, `time`, `slow_down`): `new` when given (or more of it),
    /// `last_lap` on the last lap to serve it where the game counts them,
    /// `served` when it is gone after the pit lane, `cleared` when it is
    /// gone without.
    PenaltyToServe {
        kind: String,
        state: String,
        #[serde(default = "one", skip_serializing_if = "is_one")]
        count: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seconds: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        laps_left: Option<i32>,
    },
    /// The player's lap will not count (track limits).
    LapInvalidated {
        lap: Option<i32>,
    },
    /// A tyre of the player's car is too hot or too cold, for a while
    /// (`corner`: lf, rf, lr, rr; `state`: hot, cold).
    TyreTemp {
        corner: String,
        temp_c: f64,
        state: String,
    },
    /// A tyre is worn down to a step (50, 30, 15 % of tread left).
    TyreWear {
        corner: String,
        tread_pct: f64,
    },
    /// The brakes of a corner glow, for a while.
    BrakeTemp {
        corner: String,
        temp_c: f64,
    },
    /// The pit window opened or closed.
    PitWindow {
        open: bool,
    },
    /// The stop the rules require is not made yet, in a race: `closing`
    /// (the last lap of a window in laps, with `laps_left` 1; two minutes
    /// or less before the end of one in minutes, with `time_left_s`), or
    /// `missed` once the window closed without it.
    MandatoryStop {
        kind: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        laps_left: Option<i32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        time_left_s: Option<f64>,
    },
    /// The track warmed or cooled by a few degrees.
    TrackTemp {
        from_c: f64,
        to_c: f64,
    },
    /// How much of the race is left: `half time`, `10 minutes left`,
    /// `5 laps left`...
    RaceProgress {
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        time_left_s: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        laps_left: Option<i32>,
    },
    /// The game was told something (`done`), or a command was refused.
    Control {
        capability: String,
        done: bool,
        detail: String,
    },
    /// A car to let by or to pass: `being_lapped`, `lapping`, `faster_class`
    /// (behind), `slower_class` (ahead; `battling` a car of its own class).
    Traffic {
        car_idx: usize,
        number: String,
        driver: String,
        kind: String,
        gap_s: f64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        battling: bool,
    },
    /// Out of a race, at the player's line, with the clock running out:
    /// `one_more` (time for another lap after this one) or `last_lap` (this
    /// is the last one that starts in time), by the player's lap time.
    SessionClock {
        kind: String,
        time_left_s: f64,
        lap_s: f64,
    },
    /// A push-to-pass (or overtake button, or boost) used in a race, told as
    /// it ends: what is left, in the game's own unit (uses, seconds or
    /// percent, by game and car), where it shows one.
    PushToPass {
        left: Option<i32>,
    },
    /// A hybrid's battery under a low level (25 %, 10 %) at the line in a
    /// race, once each: in percent, with what the last lap used and how
    /// many laps that leaves at that use.
    Battery {
        pct: f64,
        used_pct: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        laps_left: Option<f64>,
    },
    /// A wheel of the player's car locked on the brakes (25 % slower than
    /// the car for 0.3 s), where the game tells the wheels' speeds while
    /// driving: once a lap at most. `wheel` lf/rf/lr/rr, `axle`
    /// front/rear, and the corner where the track is known.
    LockUp {
        wheel: String,
        axle: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        corner: Option<String>,
    },
    /// A wheel of the player's car spinning on the throttle (25 % faster
    /// than the car for 0.3 s, from 5 m/s), likewise: once a lap at most.
    WheelSpin {
        wheel: String,
        axle: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        corner: Option<String>,
    },
    /// A tyre losing air: 30 kPa under the highest it reached on this set
    /// for 3 s while racing. In kPa.
    TyrePressureLoss {
        corner: String,
        kpa: f64,
        from_kpa: f64,
    },
    /// The player's engine stalled on the track while racing, for a second
    /// (not in the pit lane): once a stall.
    EngineStalled,
    /// DRS may be opened (now or at the next zone), in a race: once a lap at
    /// most.
    DrsAvailable,
    /// Where the player came out of the start, told at the end of the first
    /// lap of a race: from the grid (the game's, else the place at the green)
    /// to the place now.
    RaceStart {
        from: u32,
        to: u32,
    },
    /// The crew finished with the player's car in its box: go. With how
    /// long they worked on it.
    PitStopDone {
        service_s: f64,
    },
    /// The player is about to enter the pit lane (the box was called for
    /// this lap, the game has a stop planned, or a penalty is to be served)
    /// with the pit limiter off: once a lap, a few percent of the lap before
    /// where cars enter.
    PitLimiterOff {
        /// Part of the lap to the pit entry, 0-100.
        to_pit_pct: f64,
    },
    /// The player over the pit lane's speed limit for a moment, once a visit.
    PitSpeeding {
        speed_kmh: f64,
        limit_kmh: f64,
        /// Whether the pit limiter was on (a limiter set too high, or none
        /// on this car), as the game shows it.
        #[serde(default)]
        limiter_on: bool,
    },
    /// The rival the driver named (`vr rival`), at each of the player's laps
    /// of a race: seconds it is ahead (negative: behind), whole laps
    /// between, how the gap goes (negative: shrinking) and its last lap
    /// against the player's (negative: it was faster).
    Rival {
        car_idx: usize,
        number: String,
        driver: String,
        gap_s: f64,
        laps: i32,
        trend_s_per_lap: Option<f64>,
        last_lap_delta_s: Option<f64>,
        place: Option<u32>,
    },
    /// How the gap to the car ahead or behind goes, told every few laps of a
    /// race: `catching` (ahead, closing), `caught` (behind, closing),
    /// `pulling_away` (behind, growing).
    GapTrend {
        car_idx: usize,
        number: String,
        driver: String,
        kind: String,
        gap_s: f64,
        /// Change of the gap per lap; negative: shrinking.
        trend_s_per_lap: f64,
    },
}

fn one() -> u32 {
    1
}

fn is_one(n: &u32) -> bool {
    *n == 1
}

#[derive(Debug, Clone)]
pub struct EventLog {
    next_seq: u64,
    buf: VecDeque<Event>,
    cap: usize,
}

impl Default for EventLog {
    fn default() -> Self {
        Self::with_capacity(1000)
    }
}

impl EventLog {
    pub fn with_capacity(cap: usize) -> Self {
        Self {
            next_seq: 1,
            buf: VecDeque::new(),
            cap,
        }
    }

    pub fn push(&mut self, session_time_s: f64, timestamp_ms: i64, kind: EventKind, text: String) {
        let ev = Event {
            seq: self.next_seq,
            session_time_s,
            timestamp_ms,
            kind,
            text,
        };
        self.next_seq += 1;
        if self.buf.len() == self.cap {
            self.buf.pop_front();
        }
        self.buf.push_back(ev);
    }

    /// Events with `seq > since`, oldest first, at most `limit` (newest kept).
    pub fn since(&self, since: u64, limit: usize) -> Vec<Event> {
        let all: Vec<&Event> = self.buf.iter().filter(|e| e.seq > since).collect();
        let skip = all.len().saturating_sub(limit);
        all.into_iter().skip(skip).cloned().collect()
    }

    pub fn last(&self, n: usize) -> Vec<Event> {
        self.since(0, n)
    }

    /// Sequence number of the newest event (0 when empty).
    pub fn last_seq(&self) -> u64 {
        self.next_seq - 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_single_penalty_leaves_its_count_out() {
        let pen = |count| EventKind::PenaltyToServe {
            kind: "drive_through".into(),
            state: "given".into(),
            count,
            seconds: None,
            laps_left: None,
        };
        let one = serde_json::to_value(pen(1)).unwrap();
        assert_eq!(
            one,
            serde_json::json!({"type": "penalty_to_serve", "kind": "drive_through", "state": "given"})
        );
        assert_eq!(serde_json::to_value(pen(2)).unwrap()["count"], 2);
        let back: EventKind = serde_json::from_value(one).unwrap();
        assert_eq!(back, pen(1));
    }
}
