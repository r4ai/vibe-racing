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
    /// The track got wetter or drier.
    WeatherChanged {
        from: String,
        to: String,
    },
    /// The car needs repairs, or runs too hot or short of pressure.
    Damage {
        warning: vr_core::Warning,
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
    /// A car to let by or to pass: `being_lapped`, `lapping`, `faster_class`.
    Traffic {
        car_idx: usize,
        number: String,
        driver: String,
        kind: String,
        gap_s: f64,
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
    /// race, once each: in percent, with what the last lap used.
    Battery {
        pct: f64,
        used_pct: Option<f64>,
    },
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
