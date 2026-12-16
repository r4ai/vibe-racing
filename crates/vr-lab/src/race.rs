//! A session as it went: each lap with its position and what happened on
//! it (flags, places won and lost, the pits, incidents), and the garage
//! setup next to the one run before with the same car and track. What the
//! browser page showed before the studio, now for the studio and `vr lab`.

use serde::Serialize;
use vr_core::{Flag, Setup};
use vr_engine::render::fmt_lap;
use vr_engine::{Event, EventKind};
use vr_engine::{SessionRecord, StandingRow};
use vr_server::SessionStore;

/// One lap of the player and what happened on it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LapLog {
    pub lap: i32,
    /// None for the lap still running when the session ended.
    pub time_s: Option<f64>,
    pub position: Option<u32>,
    pub pit: bool,
    pub invalid: bool,
    pub caution: bool,
    pub fuel_used_l: Option<f64>,
    /// Seconds behind the car one place ahead as the lap ended, and the
    /// car one place behind behind the player: whether a gap closed or
    /// grew. From when each crossed the line on the same lap.
    pub ahead_s: Option<f64>,
    pub behind_s: Option<f64>,
    /// Who those cars were: `#2 A. Senna`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ahead: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub behind: Option<String>,
    /// The player had an incident or went off on the lap.
    pub incident: bool,
    pub events: Vec<String>,
}

impl LapLog {
    /// The lap says nothing about pace: the pits, a flag, an incident or
    /// a time that does not count.
    pub fn compromised(&self) -> bool {
        self.pit || self.invalid || self.caution || self.incident
    }
}

/// The gap to the leader on the final standings: laps down for a car
/// lapped, as timing screens show it, else the time.
pub fn gap_text(laps: Option<i32>, leader_laps: Option<i32>, gap_s: Option<f64>) -> String {
    if let (Some(n), Some(lead)) = (laps, leader_laps)
        && n < lead
    {
        return format!("+{} 周", lead - n);
    }
    match gap_s {
        None => "--".into(),
        Some(g) if g.abs() < 0.0005 => "トップ".into(),
        Some(g) => format!("+{g:.3}"),
    }
}

/// A car's gap to the leader where the race ended: when it crossed the
/// line on its last lap against when the leader crossed it on that lap,
/// the same way the lap log reads the gaps. The game's live gap, taken
/// as the cars stopped one by one, where the laps were not kept.
pub fn finish_gap(r: &SessionRecord, s: &StandingRow) -> Option<f64> {
    let laps_of = |row: &StandingRow| {
        if row.is_player {
            Some(r.laps.as_slice())
        } else {
            r.others
                .iter()
                .find(|c| c.car.number == row.car.number)
                .map(|c| c.laps.as_slice())
        }
    };
    let crossed = || {
        let mine = laps_of(s)?.last()?;
        let leader = laps_of(r.standings.first()?)?
            .iter()
            .find(|l| l.lap == mine.lap)?;
        Some(mine.session_time_s - leader.session_time_s)
    };
    crossed().or(s.gap_to_leader_s)
}

/// The best of a session's laps that count for pace ([`crate::sheet::counts`]).
pub fn best_lap(r: &SessionRecord) -> Option<f64> {
    best_counted(r).map(|(_, t)| t)
}

/// The lap of [`best_lap`] and its time.
pub fn best_counted(r: &SessionRecord) -> Option<(i32, f64)> {
    counted_laps(r)
        .into_iter()
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// The timed laps that count for pace, in order, with their times: the
/// laps of a run worth comparing against.
pub fn counted_laps(r: &SessionRecord) -> Vec<(i32, f64)> {
    r.laps
        .iter()
        .zip(crate::sheet::counts(r))
        .filter(|(_, counts)| *counts)
        .filter_map(|(l, _)| Some((l.lap, l.time_s?)))
        .collect()
}

/// The lap the dashboard's `best` names: the fastest outside the pits and
/// not taken away.
pub fn best_clean(r: &SessionRecord) -> Option<i32> {
    crate::board::best(
        r.laps
            .iter()
            .map(|l| (l.lap, l.time_s, !l.pit && !l.invalid)),
    )
}

/// One lap of the player beside the same lap of another car.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RivalLap {
    pub lap: i32,
    pub mine_s: Option<f64>,
    pub theirs_s: Option<f64>,
    /// Behind them at the line, seconds (− ahead): when each crossed it
    /// at the end of the lap.
    pub gap_s: f64,
    /// Both laps are pace: the player's by [`crate::sheet::counts`], the
    /// other's not the first, not in or out of the pits, no flag, valid.
    pub counted: bool,
}

/// The player's pace against another car's, lap by lap.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Rival {
    pub number: String,
    pub driver: String,
    pub laps: Vec<RivalLap>,
    /// Mean of mine − theirs over the laps both counted, seconds: + slower.
    pub pace_s: Option<f64>,
    pub counted: usize,
    /// Best counted lap, mine − theirs.
    pub best_s: Option<f64>,
}

/// Whether lap `k` is a stop's in-lap, by which laps touched the pit
/// road: the first of a run of them, not the session's first lap (out of
/// the pits at the start). With the line in the pit lane the stop marks two
/// laps, in and out; the stint ends after the first.
pub fn in_lap(k: usize, pit: impl Fn(usize) -> bool) -> bool {
    k > 0 && pit(k) && !pit(k - 1)
}

/// Whether lap `k` is the lap out of the pits that the pit road did not
/// mark: the one after a stop marked on a single lap. Its tyres are cold
/// and its tank full, so it is no pace. After a stop marked on two laps the
/// second is the out-lap; after the session's first lap out of the pits
/// the next one is not.
pub fn out_lap(k: usize, pit: impl Fn(usize) -> bool) -> bool {
    k >= 2 && !pit(k) && pit(k - 1) && !pit(k - 2)
}

/// Below this speed (over a row of the lap) the car stands in the box.
pub const STANDING_KMH: f64 = 1.0;

/// A stop in the pits: what an engineer reads first after one.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Stop {
    pub in_lap: i32,
    /// The lap after the stop's in-lap.
    pub out_lap: Option<i32>,
    /// Pit lane entry to exit, from the player's lane events.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lane_s: Option<f64>,
    /// Standing in the box, read off the laps' speed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub still_s: Option<f64>,
    /// Fuel put in, read off the laps' fuel level.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fuel_l: Option<f64>,
    /// What the stop cost on the clock: its in-lap and out-lap against
    /// two laps at the stint's pace ([`crate::pace::stop_lost_s`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lost_s: Option<f64>,
}

/// The player's stops of a run ([`in_lap`]), each with its lane time (the
/// k-th entry and exit of the player's lane events, when there are as many
/// as stops) and what the in-lap and an out-lap on the pit road tell of
/// the standing and the fuel (`data`, a lap each of `r.laps`, with
/// `fuel_l`).
pub fn stops(r: &SessionRecord, data: &[Option<&crate::lap::LapData>]) -> Vec<Stop> {
    let pit = |k: usize| r.laps[k].pit;
    let ins: Vec<usize> = (0..r.laps.len()).filter(|&k| in_lap(k, pit)).collect();
    let mut lane = Vec::new();
    let mut entered = None;
    for e in &r.events {
        match &e.kind {
            EventKind::PitEntry { is_player, .. } if *is_player => {
                entered = Some(e.session_time_s);
            }
            EventKind::PitExit { is_player, .. } if *is_player => {
                if let Some(t) = entered.take() {
                    lane.push(e.session_time_s - t);
                }
            }
            _ => {}
        }
    }
    let lane_told = lane.len() == ins.len();
    ins.iter()
        .enumerate()
        .map(|(j, &k)| {
            // The in-lap, and the next one when the stop marks it too.
            let laps: Vec<&crate::lap::LapData> = [
                Some(k),
                (k + 1 < r.laps.len() && pit(k + 1)).then_some(k + 1),
            ]
            .into_iter()
            .flatten()
            .filter_map(|i| data.get(i).copied().flatten())
            .collect();
            // Standing, and the fuel put in while standing (the level
            // sloshes on the move): summed over the laps of the stop. A row
            // stands when it goes slower than STANDING_KMH to the next: the
            // rows of a lap only go forward, so a stop is one long row.
            let mut still = 0.0;
            let mut fuel = 0.0;
            for l in &laps {
                let level = l.channel("fuel_l");
                for i in 0..l.distance.len() {
                    let Some(dt) = crate::lap::row_seconds(&l.time, i) else {
                        continue;
                    };
                    let Some(next) = l.distance.get(i + 1) else {
                        continue;
                    };
                    if (next - l.distance[i]) / dt * 3.6 >= STANDING_KMH {
                        continue;
                    }
                    still += dt;
                    if let Some(f) = level.and_then(|f| Some(f.get(i + 1)? - f.get(i)?)) {
                        fuel += f.max(0.0);
                    }
                }
            }
            Stop {
                in_lap: r.laps[k].lap,
                out_lap: r.laps.get(k + 1).map(|l| l.lap),
                lane_s: lane_told.then(|| lane[j]),
                still_s: (still > 0.0).then_some(still),
                fuel_l: (fuel > 0.0).then_some(fuel),
                lost_s: None,
            }
        })
        .collect()
}

/// The player against car `number` of the race, on the laps both ran.
pub fn rival(r: &SessionRecord, number: &str) -> Option<Rival> {
    let car = r.others.iter().find(|c| c.car.number == number)?;
    let mine = crate::sheet::counts(r);
    // Their first lap goes with mine, which never counts.
    let theirs = |k: usize| {
        let l = &car.laps[k];
        !out_lap(k, |j| car.laps[j].pit) && !l.pit && !l.caution && !l.invalid && l.time_s.is_some()
    };
    let laps: Vec<RivalLap> = r
        .laps
        .iter()
        .zip(&mine)
        .filter_map(|(l, &m)| {
            let k = car.laps.iter().position(|o| o.lap == l.lap)?;
            Some(RivalLap {
                lap: l.lap,
                mine_s: l.time_s,
                theirs_s: car.laps[k].time_s,
                gap_s: l.session_time_s - car.laps[k].session_time_s,
                counted: theirs(k) && m,
            })
        })
        .collect();
    let diffs: Vec<f64> = laps
        .iter()
        .filter(|l| l.counted)
        .filter_map(|l| Some(l.mine_s? - l.theirs_s?))
        .collect();
    let best = |t: &dyn Fn(&RivalLap) -> Option<f64>| {
        laps.iter()
            .filter(|l| l.counted)
            .filter_map(t)
            .min_by(f64::total_cmp)
    };
    let best_s = best(&|l| l.mine_s)
        .zip(best(&|l| l.theirs_s))
        .map(|(m, t)| m - t);
    Some(Rival {
        number: car.car.number.clone(),
        driver: car.car.driver.clone(),
        pace_s: (!diffs.is_empty()).then(|| diffs.iter().sum::<f64>() / diffs.len() as f64),
        counted: diffs.len(),
        best_s,
        laps,
    })
}

impl Rival {
    /// As told: `#7 Rossi とのペース: +0.214 s/周（比較 12 周）· 比較周のベスト差 +0.100 s`.
    pub fn told(&self) -> String {
        let pace = self.pace_s.map_or("--".into(), |p| format!("{p:+.3} s/周"));
        let best = self
            .best_s
            .map_or(String::new(), |b| format!("· 比較周のベスト差 {b:+.3} s"));
        format!(
            "#{} {} とのペース: {pace}（比較 {} 周、+ は自分が遅い）{best}",
            self.number, self.driver, self.counted
        )
    }
}

/// A flag by its name on a Japanese timing screen.
pub fn flag_name(f: Flag) -> String {
    match f {
        Flag::Green => "緑旗".into(),
        Flag::Yellow => "黄旗".into(),
        Flag::YellowWaving => "黄旗（振動表示）".into(),
        Flag::Caution => "セーフティカー".into(),
        Flag::Red => "赤旗".into(),
        Flag::Blue => "青旗".into(),
        Flag::White => "白旗".into(),
        Flag::Checkered => "チェッカー".into(),
        Flag::Black => "黒旗".into(),
        Flag::Repair => "オレンジボール".into(),
        other => format!("{other:?}"),
    }
}

/// What an event says to the driver, in Japanese; none for what does not
/// belong in the log (laps, phases, other cars' stops).
pub fn say(e: &Event) -> Option<String> {
    Some(match &e.kind {
        EventKind::FlagRaised { flag } => flag_name(*flag),
        EventKind::PositionChanged { from, to } => format!("P{from} → P{to}"),
        EventKind::PersonalBest { time_s, .. } => format!("自己ベスト {}", fmt_lap(*time_s)),
        EventKind::PitEntry { is_player, .. } if *is_player => "ピットイン".into(),
        EventKind::PitExit { is_player, .. } if *is_player => "ピットアウト".into(),
        // The running total only once there is one beyond this.
        EventKind::Incident { added, total, .. } if added < total => {
            format!("インシデント +{added}x（計 {total}x）")
        }
        EventKind::Incident { added, .. } => format!("インシデント +{added}x"),
        EventKind::FuelLow { laps } => format!("燃料 あと {laps:.1} 周"),
        EventKind::OffTrack { .. } => "コースアウト".into(),
        EventKind::Adjustment { control, from, to } => adjustment(control, *from, *to),
        EventKind::PartDamage { part, pct, .. } => format!("損傷 {part} {pct:.0}%"),
        EventKind::RaceStart { from, to } if from == to => format!("スタート P{from} キープ"),
        EventKind::RaceStart { from, to } => format!("スタート P{from} → P{to}"),
        // What decides a result, in the engine's own words.
        EventKind::Penalty { .. }
        | EventKind::PenaltyToServe { .. }
        | EventKind::LapInvalidated { .. }
        | EventKind::WeatherChanged { .. }
        | EventKind::TyreChange { .. }
        | EventKind::PitStopDone { .. }
        | EventKind::PitSpeeding { .. }
        | EventKind::Retired { .. }
        | EventKind::DriverChanged { .. }
        | EventKind::EngineStalled => e.text.clone(),
        // Laps, phases, flags cleared, other cars' stops and the radio's
        // running commentary (gaps, traffic, temperatures, pace): told
        // live, noise afterwards.
        _ => return None,
    })
}

/// Seconds between the player and the car `by` places away (-1 ahead, 1
/// behind) at the end of `lap`, positive either way.
fn gap(r: &SessionRecord, lap: &vr_engine::LapRecord, by: i64) -> Option<(f64, String)> {
    let place = i64::from(lap.position?) + by;
    let (car, other) = r.others.iter().find_map(|c| {
        c.laps
            .iter()
            .find(|o| o.lap == lap.lap && o.position.map(i64::from) == Some(place))
            .map(|o| (&c.car, o))
    })?;
    Some((
        (lap.session_time_s - other.session_time_s).abs(),
        format!("#{} {}", car.number, car.driver),
    ))
}

/// The player's laps with the events of each: an event belongs to the lap
/// that ends at or after it. Events after the last lap make a lap of their
/// own, still running.
pub fn log(r: &SessionRecord) -> Vec<LapLog> {
    let mut laps: Vec<LapLog> = r
        .laps
        .iter()
        .map(|l| {
            let (ahead_s, ahead) = gap(r, l, -1).unzip();
            let (behind_s, behind) = gap(r, l, 1).unzip();
            LapLog {
                lap: l.lap,
                time_s: l.time_s,
                position: l.position,
                pit: l.pit,
                invalid: l.invalid,
                caution: l.caution,
                fuel_used_l: l.fuel_used_l,
                ahead_s,
                behind_s,
                ahead,
                behind,
                incident: false,
                events: Vec::new(),
            }
        })
        .collect();
    let ends: Vec<f64> = r.laps.iter().map(|l| l.session_time_s).collect();
    let mut running = Vec::new();
    // Places swapped back and forth in a fight say less than where the lap
    // ended: one line per lap, from the first place to the last.
    let mut moved: Vec<Option<(usize, u32, u32)>> = vec![None; laps.len() + 1];
    for e in &r.events {
        let i = ends
            .iter()
            .position(|end| e.session_time_s <= *end)
            .unwrap_or(laps.len());
        if i < laps.len()
            && matches!(
                e.kind,
                EventKind::Incident { .. } | EventKind::OffTrack { .. }
            )
        {
            laps[i].incident = true;
        }
        let into = if i < laps.len() {
            &mut laps[i].events
        } else {
            &mut running
        };
        if let EventKind::PositionChanged { from, to } = e.kind {
            match &mut moved[i] {
                Some((_, _, last)) => *last = to,
                none => {
                    *none = Some((into.len(), from, to));
                    into.push(String::new());
                }
            }
            continue;
        }
        if let Some(text) = say(e) {
            into.push(text);
        }
    }
    for (i, m) in moved.into_iter().enumerate() {
        let Some((at, from, to)) = m else { continue };
        let caution = laps.get(i).is_some_and(|l| l.caution);
        let into = if i < laps.len() {
            &mut laps[i].events
        } else {
            &mut running
        };
        match from.cmp(&to) {
            std::cmp::Ordering::Equal => {
                into.remove(at);
            }
            // A place taken on a lap under a flag may have to be given back.
            std::cmp::Ordering::Greater if caution => {
                into[at] = format!("P{from} → P{to}（黄旗中）");
            }
            _ => into[at] = format!("P{from} → P{to}"),
        }
    }
    if !running.is_empty() {
        laps.push(LapLog {
            lap: r.laps.last().map_or(1, |l| l.lap + 1),
            time_s: None,
            position: None,
            pit: false,
            invalid: false,
            caution: false,
            fuel_used_l: None,
            ahead_s: None,
            behind_s: None,
            ahead: None,
            behind: None,
            incident: false,
            events: running,
        });
    }
    laps
}

/// Where on `lap` the driver changed something in the car (brake bias,
/// traction control): the distance and what changed, for the graphs. Only
/// changes made while the lap ran, placed by the time into the lap.
pub fn adjustments_on(r: &SessionRecord, lap: &crate::lap::LapData) -> Vec<(f64, String)> {
    let Some(end) = r.laps.iter().find(|l| l.lap == lap.lap) else {
        return Vec::new();
    };
    let start = r
        .laps
        .iter()
        .filter(|l| l.session_time_s < end.session_time_s)
        .map(|l| l.session_time_s)
        .fold(f64::NAN, f64::max);
    let start = if start.is_nan() {
        end.session_time_s - lap.time.last().copied().unwrap_or(0.0)
    } else {
        start
    };
    r.adjustments
        .iter()
        .filter(|a| a.session_time_s > start && a.session_time_s <= end.session_time_s)
        .filter_map(|a| {
            let into = a.session_time_s - start;
            let i = lap.time.partition_point(|t| *t < into);
            let m = *lap.distance.get(i).or(lap.distance.last())?;
            Some((m, adjustment(&a.control, a.from, a.to)))
        })
        .collect()
}

/// One item of the garage setup.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SetupRow {
    /// `Chassis/Front` of `Chassis/Front/ArbBlades`.
    pub group: String,
    pub name: String,
    pub value: String,
    /// The value in the setup compared with, when it differs (`--` where
    /// it had none).
    pub before: Option<String>,
    /// How far the value moved, with its unit, where both are numbers:
    /// `+1 deg`, `-0.5 pt`（割合の変化はポイント）.
    pub delta: Option<String>,
}

/// A setup key as words: `ColdPressure` → `Cold Pressure`,
/// `LeftFront` → `Left Front`, `ARBSetting` → `ARB Setting`. The keys
/// stay as the game wrote them (agents look them up); this is only for
/// reading.
pub fn words(key: &str) -> String {
    let chars: Vec<char> = key.chars().collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if i > 0 && c.is_uppercase() {
            let prev = chars[i - 1];
            let next_lower = chars.get(i + 1).is_some_and(|n| n.is_lowercase());
            if prev.is_lowercase() || prev.is_ascii_digit() || (prev.is_uppercase() && next_lower) {
                out.push(' ');
            }
        }
        out.push(c);
    }
    out
}

/// Setup words in Japanese, longest first: the words of [`words`], lower
/// case. A word not here stays as the game wrote it.
const JAPANESE: [(&str, &str); 44] = [
    ("brake pressure bias", "ブレーキバランス"),
    ("anti roll bar", "スタビライザー"),
    ("traction control", "トラクションコントロール"),
    ("starting pressure", "冷間空気圧"),
    ("cold pressure", "冷間空気圧"),
    ("ride height", "車高"),
    ("wing angle", "ウイング角"),
    ("wing setting", "ウイング"),
    ("spring rate", "スプリングレート"),
    ("bump stiff", "バンプ"),
    ("rebound stiff", "リバウンド"),
    ("ls bump", "低速バンプ"),
    ("hs bump", "高速バンプ"),
    ("ls rebound", "低速リバウンド"),
    ("hs rebound", "高速リバウンド"),
    ("brake bias", "ブレーキバランス"),
    ("fuel level", "燃料"),
    ("diff preload", "デフプリロード"),
    ("toe in", "トー"),
    ("left front", "左フロント"),
    ("right front", "右フロント"),
    ("left rear", "左リア"),
    ("right rear", "右リア"),
    ("in car dials", "車内調整"),
    ("arb", "スタビライザー"),
    ("blades", "ブレード"),
    ("camber", "キャンバー"),
    ("caster", "キャスター"),
    ("toe", "トー"),
    ("front", "フロント"),
    ("rear", "リア"),
    ("tyres", "タイヤ"),
    ("tires", "タイヤ"),
    ("chassis", "シャシー"),
    ("brakes", "ブレーキ"),
    ("dampers", "ダンパー"),
    ("damper", "ダンパー"),
    ("aero", "エアロ"),
    ("drivetrain", "駆動系"),
    ("gear", "ギア"),
    ("preload", "プリロード"),
    ("bump", "バンプ"),
    ("rebound", "リバウンド"),
    ("spring", "スプリング"),
];

/// A setup key read in Japanese where its words are known: `ColdPressure`
/// → `冷間空気圧`, `LeftFront` → `左フロント`, `ArbBlades` →
/// `スタビライザーブレード`. Unknown words stay in English, spaced by
/// [`words`]. For reading only; the key is what agents look up.
pub fn label(key: &str) -> String {
    let spaced = words(key);
    let given: Vec<&str> = spaced.split(' ').filter(|w| !w.is_empty()).collect();
    let lower: Vec<String> = given.iter().map(|w| w.to_lowercase()).collect();
    let mut pieces: Vec<String> = Vec::new();
    // What is left to read: each piece takes its words off the front, so
    // the reading always moves on.
    let (mut rest, mut rest_given) = (&lower[..], &given[..]);
    while let Some(first) = rest_given.first() {
        let found = JAPANESE.iter().find_map(|(en, ja)| {
            let n = en.split(' ').count();
            (rest.get(..n)?.join(" ") == *en).then_some((n, ja))
        });
        let (n, piece) = match found {
            Some((n, ja)) => (n, ja.to_string()),
            None => (1, first.to_string()),
        };
        pieces.push(piece);
        (rest, rest_given) = (&rest[n..], &rest_given[n..]);
    }
    // Japanese runs on without spaces; a space sets English apart.
    let mut out = String::new();
    for p in pieces {
        let english = p.is_ascii();
        if out.chars().last().is_some_and(|c| c.is_ascii()) || (english && !out.is_empty()) {
            out.push(' ');
        }
        out.push_str(&p);
    }
    out
}

/// `now - before` where both start with a number and share a unit.
pub fn delta(before: &str, now: &str) -> Option<String> {
    fn split(v: &str) -> Option<(f64, &str, usize)> {
        let v = v.trim();
        let end = v
            .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+'))
            .unwrap_or(v.len());
        let num = &v[..end];
        let decimals = num.split_once('.').map_or(0, |(_, d)| d.len());
        Some((num.parse().ok()?, v[end..].trim(), decimals))
    }
    let (b, unit_b, db) = split(before)?;
    let (n, unit, dn) = split(now)?;
    if unit != unit_b {
        return None;
    }
    let d = n - b;
    let places = db.max(dn);
    let mut out = format!("{d:+.places$}");
    // A change of a share is in points: 56.5 % to 56 % is -0.5 pt.
    let unit = if unit == "%" { "pt" } else { unit };
    if !unit.is_empty() {
        out.push(' ');
        out.push_str(unit);
    }
    Some(out)
}

/// The items of `now`, each with what `before` had where it differs.
pub fn setup_rows(now: &Setup, before: Option<&Setup>) -> Vec<SetupRow> {
    now.items
        .iter()
        .map(|i| {
            let (group, name) = i.path.rsplit_once('/').unwrap_or(("", &i.path));
            let was = before.map(|b| b.items.iter().find(|o| o.path == i.path));
            let before = match was {
                Some(Some(o)) if o.value != i.value => Some(o.value.clone()),
                Some(None) => Some("--".into()),
                _ => None,
            };
            SetupRow {
                group: group.to_string(),
                name: name.to_string(),
                value: i.value.clone(),
                delta: before.as_deref().and_then(|b| delta(b, &i.value)),
                before,
            }
        })
        .collect()
}

/// The newest session before `r` with the same car and track and a setup.
pub fn previous(store: &SessionStore, r: &SessionRecord) -> Option<SessionRecord> {
    store.list().into_iter().find(|o| {
        o.started_ms < r.started_ms
            && o.setup.is_some()
            && o.car.is_some()
            && o.car == r.car
            && o.track == r.track
    })
}

/// The run a session is compared with by default: the last before it
/// with a setup ([`previous`]), else the last before it at all.
pub fn last_run(store: &SessionStore, r: &SessionRecord) -> Option<SessionRecord> {
    previous(store, r).or_else(|| {
        runs_like(store, r)
            .into_iter()
            .find(|o| o.started_ms < r.started_ms)
    })
}

/// Every other run of the same car on the same track, newest first, with
/// or without a setup: what a run can be compared with.
pub fn runs_like(store: &SessionStore, r: &SessionRecord) -> Vec<SessionRecord> {
    store
        .list()
        .into_iter()
        .filter(|o| o.id != r.id && o.car.is_some() && o.car == r.car && o.track == r.track)
        .collect()
}

/// The gaps to the car ahead and the car behind over the race, as runs of
/// (lap, seconds): whether the player closed on the one and pulled away
/// from the other. A run ends where the car ahead or behind is another
/// one (by its name, else by the player's position changing), and where a
/// lap has no gap.
pub fn gaps(log: &[LapLog]) -> [Vec<Vec<(f64, f64)>>; 2] {
    type Side = fn(&LapLog) -> (Option<f64>, Option<&str>);
    let along = |side: Side| {
        let mut runs: Vec<Vec<(f64, f64)>> = Vec::new();
        // Who was there on the lap before, where it had a gap.
        let mut before = None;
        for l in log {
            let (Some(g), who) = side(l) else {
                before = None;
                continue;
            };
            let now = Some((l.position, who));
            match runs.last_mut() {
                Some(run) if before == now => run.push((f64::from(l.lap), g)),
                _ => runs.push(vec![(f64::from(l.lap), g)]),
            }
            before = now;
        }
        runs
    };
    [
        along(|l| (l.ahead_s, l.ahead.as_deref())),
        along(|l| (l.behind_s, l.behind.as_deref())),
    ]
}

/// A control turned in the car, for a person: `ブレーキバランス 56.5 → 56.0 %`.
/// The ids are the same in every game; an id not known here is shown as
/// it is.
pub fn adjustment(control: &str, from: f64, to: f64) -> String {
    let (name, unit) = match control {
        "brake_bias" => ("ブレーキバランス", " %"),
        "traction_control" => ("TC", ""),
        "traction_control2" => ("TC2", ""),
        "abs" => ("ABS", ""),
        "engine_brake" => ("エンジンブレーキ", ""),
        "anti_roll_front" => ("フロントスタビ", ""),
        "anti_roll_rear" => ("リアスタビ", ""),
        _ => (control, ""),
    };
    // Both to the same places: 56.5 → 56.0, not 56.5 → 56.
    let places = |v: f64| v.to_string().split_once('.').map_or(0, |(_, d)| d.len());
    let p = places(from).max(places(to));
    format!("{name} {from:.p$} → {to:.p$}{unit}")
}

#[cfg(test)]
pub(crate) mod tests {
    use vr_core::SetupItem;
    use vr_engine::LapRecord;

    use super::*;

    pub(crate) fn record() -> SessionRecord {
        SessionRecord {
            id: "s".into(),
            game: "synthetic".into(),
            started_ms: 0,
            updated_ms: 0,
            duration_s: 0.0,
            kind: vr_core::SessionKind::Race,
            track: None,
            sectors: vec![],
            uid: None,
            car: None,
            player: None,
            laps_completed: 0,
            laps: vec![],
            standings: vec![],
            others: vec![],
            events: vec![],
            fuel: None,
            weather: None,
            setup: None,
            adjustments: vec![],
            handling: vec![],
            chassis: None,
            note: None,
            tags: vec![],
        }
    }

    fn event(t: f64, kind: EventKind) -> Event {
        Event {
            seq: 0,
            session_time_s: t,
            timestamp_ms: 0,
            kind,
            text: "raw".into(),
        }
    }

    pub(crate) fn lap(n: i32, end: f64) -> LapRecord {
        LapRecord {
            lap: n,
            time_s: Some(90.0),
            fuel_used_l: None,
            pit: n == 2,
            caution: n == 3,
            position: Some(n as u32),
            session_time_s: end,
            invalid: n == 3,
        }
    }

    #[test]
    fn a_stop_is_read_off_the_laps_on_the_pit_road() {
        let pits = |p: &[bool]| {
            let p = p.to_vec();
            move |j: usize| p[j]
        };
        // One lap in the pits: in at 2, out at 3.
        let one = pits(&[false, false, true, false, false]);
        assert_eq!(
            (0..5).map(|k| in_lap(k, &one)).collect::<Vec<_>>(),
            [false, false, true, false, false]
        );
        assert_eq!(
            (0..5).map(|k| out_lap(k, &one)).collect::<Vec<_>>(),
            [false, false, false, true, false]
        );
        // Two: in at 2, the out-lap is 3 itself; 4 is pace.
        let two = pits(&[false, false, true, true, false]);
        assert_eq!(
            (0..5).map(|k| in_lap(k, &two)).collect::<Vec<_>>(),
            [false, false, true, false, false]
        );
        assert!((0..5).all(|k| !out_lap(k, &two)));
        // Out of the pits at the start: no stop, and the next lap is pace.
        let start = pits(&[true, false, false]);
        assert!((0..3).all(|k| !in_lap(k, &start) && !out_lap(k, &start)));
    }

    #[test]
    fn a_control_turned_reads_in_words() {
        assert_eq!(
            adjustment("brake_bias", 56.5, 56.0),
            "ブレーキバランス 56.5 → 56.0 %"
        );
        assert_eq!(adjustment("traction_control", 3.0, 2.0), "TC 3 → 2");
        assert_eq!(adjustment("traction_control2", 1.0, 2.0), "TC2 1 → 2");
        assert_eq!(adjustment("abs", 4.0, 5.0), "ABS 4 → 5");
        assert_eq!(
            adjustment("engine_brake", 1.0, 2.0),
            "エンジンブレーキ 1 → 2"
        );
        assert_eq!(
            adjustment("anti_roll_front", 1.0, 2.0),
            "フロントスタビ 1 → 2"
        );
        assert_eq!(adjustment("anti_roll_rear", 1.0, 2.0), "リアスタビ 1 → 2");
        assert_eq!(
            adjustment("boost_level", 0.25, 1.0),
            "boost_level 0.25 → 1.00"
        );
    }

    #[test]
    fn a_stop_tells_its_lane_its_standing_and_its_fuel() {
        use crate::lap::{LapData, Source};
        // Rows of a lap: distance, time and fuel level.
        let data = |n: i32, rows: &[(f64, f64, f64)]| LapData {
            session: "s".into(),
            lap: n,
            time_s: None,
            length_m: 1000.0,
            source: Source::Lake,
            distance: rows.iter().map(|r| r.0).collect(),
            time: rows.iter().map(|r| r.1).collect(),
            channels: std::collections::BTreeMap::from([(
                "fuel_l".to_string(),
                rows.iter().map(|r| r.2).collect(),
            )]),
            x: Vec::new(),
            y: Vec::new(),
        };
        let mut r = record();
        r.laps = (1..=4).map(|n| lap(n, f64::from(n) * 90.0)).collect();
        r.laps[2].pit = true;
        let player = |is_player| (is_player, "x".to_string());
        let entry = |p: bool| EventKind::PitEntry {
            car_idx: 0,
            number: "1".into(),
            driver: player(p).1,
            is_player: p,
            is_leader: false,
        };
        let exit = |p: bool| EventKind::PitExit {
            car_idx: 0,
            number: "1".into(),
            driver: player(p).1,
            is_player: p,
        };
        // Another car in and out while the player is in the lane: not the
        // player's lane time.
        r.events = vec![
            event(100.0, exit(false)),
            event(170.0, entry(true)),
            event(175.0, entry(false)),
            event(190.0, exit(false)),
            event(211.5, exit(true)),
        ];
        // In at 2 and 3 on the pit road: moving, then standing 20 s (a row
        // of the lap that goes nowhere; 0.2 m over 10 s is under 1 km/h)
        // while 30 L go in, and a slosh on the move that is not fuel.
        let in_lap = data(
            2,
            &[
                (0.0, 0.0, 10.0),
                (500.0, 20.0, 9.0),
                (900.0, 40.0, 9.5),
                (1000.0, 45.0, 9.0),
            ],
        );
        let out = data(
            3,
            &[
                (0.0, 0.0, 9.0),
                (100.0, 5.0, 8.9),
                (100.1, 15.0, 8.9),
                (100.2, 25.0, 38.9),
                (200.0, 30.0, 38.8),
            ],
        );
        let laps = [None, Some(&in_lap), Some(&out), None];
        let s = stops(&r, &laps);
        assert_eq!(
            s,
            [Stop {
                in_lap: 2,
                out_lap: Some(3),
                lane_s: Some(41.5),
                still_s: Some(20.0),
                fuel_l: Some(30.0),
                lost_s: None,
            }]
        );
        // Exactly 1 km/h over a row is moving.
        let crawl = data(3, &[(0.0, 0.0, 9.0), (1.0, 3.6, 9.0), (2.0, 7.2, 9.0)]);
        assert_eq!(
            stops(&r, &[None, None, Some(&crawl), None])[0].still_s,
            None
        );
        // Without the laps' data, the lane alone; a stop marked on one lap
        // reads that lap only.
        r.laps[2].pit = false;
        let one = stops(&r, &[None, Some(&in_lap), Some(&out), None]);
        assert_eq!(
            (one[0].lane_s, one[0].still_s, one[0].fuel_l),
            (Some(41.5), None, None)
        );
        assert_eq!(stops(&r, &[None, None, None, None])[0].still_s, None);
        // Lanes not one a stop: none told.
        r.events.pop();
        assert_eq!(stops(&r, &[None, None, None, None])[0].lane_s, None);
        // The stop at the last lap has no out-lap.
        r.laps[1].pit = false;
        r.laps[3].pit = true;
        assert_eq!(stops(&r, &[None, None, None, None])[0].out_lap, None);
    }

    #[test]
    fn events_are_told_in_japanese_or_left_out() {
        let pit = |is_player| EventKind::PitEntry {
            car_idx: 1,
            number: "7".into(),
            driver: "x".into(),
            is_player,
            is_leader: false,
        };
        let cases = [
            (EventKind::FlagRaised { flag: Flag::Yellow }, Some("黄旗")),
            (EventKind::FlagCleared { flag: Flag::Yellow }, None),
            (
                EventKind::PositionChanged { from: 5, to: 4 },
                Some("P5 → P4"),
            ),
            (
                EventKind::PersonalBest {
                    lap: 3,
                    time_s: 89.4,
                },
                Some("自己ベスト 1:29.400"),
            ),
            (pit(true), Some("ピットイン")),
            (pit(false), None),
            (
                EventKind::PitExit {
                    car_idx: 0,
                    number: "1".into(),
                    driver: "me".into(),
                    is_player: true,
                },
                Some("ピットアウト"),
            ),
            (
                EventKind::PitExit {
                    car_idx: 1,
                    number: "7".into(),
                    driver: "x".into(),
                    is_player: false,
                },
                None,
            ),
            (
                EventKind::Incident {
                    added: 2,
                    total: 4,
                    limit: None,
                },
                Some("インシデント +2x（計 4x）"),
            ),
            (
                EventKind::Incident {
                    added: 2,
                    total: 2,
                    limit: None,
                },
                Some("インシデント +2x"),
            ),
            (
                EventKind::Incident {
                    added: 2,
                    total: 3,
                    limit: None,
                },
                Some("インシデント +2x（計 3x）"),
            ),
            (EventKind::FuelLow { laps: 2.46 }, Some("燃料 あと 2.5 周")),
            (EventKind::OffTrack { lap: Some(2) }, Some("コースアウト")),
            (
                EventKind::Adjustment {
                    control: "brake_bias".into(),
                    from: 56.0,
                    to: 55.5,
                },
                Some("ブレーキバランス 56.0 → 55.5 %"),
            ),
            (
                EventKind::PartDamage {
                    part: "front".into(),
                    level: "minor".into(),
                    pct: 17.6,
                    also: vec![],
                },
                Some("損傷 front 18%"),
            ),
            (
                EventKind::LapCompleted {
                    lap: 1,
                    time_s: None,
                    position: None,
                },
                None,
            ),
            (
                EventKind::WeatherChanged {
                    from: "dry".into(),
                    to: "damp".into(),
                },
                Some("raw"),
            ),
            (EventKind::EngineStalled, Some("raw")),
            (
                EventKind::RaceStart { from: 4, to: 4 },
                Some("スタート P4 キープ"),
            ),
            (
                EventKind::RaceStart { from: 4, to: 2 },
                Some("スタート P4 → P2"),
            ),
            (EventKind::DrsAvailable, None),
        ];
        for (kind, want) in cases {
            assert_eq!(say(&event(0.0, kind.clone())).as_deref(), want, "{kind:?}");
        }
        let names: Vec<String> = [
            Flag::Green,
            Flag::YellowWaving,
            Flag::Caution,
            Flag::Red,
            Flag::Blue,
            Flag::White,
            Flag::Checkered,
            Flag::Black,
            Flag::Repair,
            Flag::Debris,
        ]
        .into_iter()
        .map(flag_name)
        .collect();
        assert_eq!(
            names,
            [
                "緑旗",
                "黄旗（振動表示）",
                "セーフティカー",
                "赤旗",
                "青旗",
                "白旗",
                "チェッカー",
                "黒旗",
                "オレンジボール",
                "Debris"
            ]
        );
    }

    #[test]
    fn a_lap_counts_for_pace_when_nothing_is_on_it_and_it_is_not_the_first() {
        let mut r = record();
        // 2 pits, 3 is under a flag and taken away; 4 goes off, 5 and 6
        // are clean, 7 has no time.
        r.laps = (1..=7).map(|n| lap(n, f64::from(n) * 90.0)).collect();
        r.laps[6].time_s = None;
        r.events = vec![event(350.0, EventKind::OffTrack { lap: Some(4) })];
        assert_eq!(
            crate::sheet::counts(&r),
            [false, false, false, false, true, true, false]
        );
        // Events after the last lap make no lap that counts.
        r.events
            .push(event(900.0, EventKind::OffTrack { lap: Some(8) }));
        assert_eq!(crate::sheet::counts(&r).len(), 7);
        // The lap out of the pits is left out like the first: with 3
        // clean, it is still the out lap after 2; 4 clean counts again.
        r.laps[2].caution = false;
        r.laps[2].invalid = false;
        r.events.clear();
        assert_eq!(
            crate::sheet::counts(&r),
            [false, false, false, true, true, true, false]
        );
    }

    #[test]
    fn the_pace_against_another_car_is_read_on_the_laps_both_count() {
        let mut r = record();
        let plain = |n: i32, t: f64| LapRecord {
            time_s: Some(t),
            pit: false,
            caution: false,
            invalid: false,
            ..lap(n, f64::from(n) * 90.0)
        };
        r.laps = [92.0, 90.5, 90.25, 90.5, 95.0, 90.0]
            .iter()
            .zip(1..)
            .map(|(&t, n)| plain(n, t))
            .collect();
        r.laps[4].pit = true;
        let mut them: Vec<LapRecord> = [91.0, 90.0, 90.5, 91.0, 90.25]
            .iter()
            .zip(1..)
            .map(|(&t, n)| plain(n, t))
            .collect();
        them[3].invalid = true;
        r.others = vec![vr_engine::CarLaps {
            car: vr_engine::CarRef {
                idx: 1,
                number: "7".into(),
                driver: "Rossi".into(),
                class_name: None,
                position: None,
                class_position: None,
            },
            laps: them,
        }];
        assert_eq!(rival(&r, "8"), None);
        let v = rival(&r, "7").unwrap();
        let counted: Vec<(i32, bool)> = v.laps.iter().map(|l| (l.lap, l.counted)).collect();
        // Lap 1 the first, lap 4 theirs invalid, lap 5 mine in the pits,
        // lap 6 not theirs at all.
        assert_eq!(
            counted,
            [(1, false), (2, true), (3, true), (4, false), (5, false)]
        );
        assert_eq!(
            (v.laps[1].mine_s, v.laps[1].theirs_s),
            (Some(90.5), Some(90.0))
        );
        r.laps[1].session_time_s = 181.5;
        assert_eq!(
            rival(&r, "7").unwrap().laps[1].gap_s,
            1.5,
            "behind at the line"
        );
        assert_eq!(
            (v.pace_s, v.counted, v.best_s),
            (Some(0.125), 2, Some(0.25))
        );
        assert_eq!(
            v.told(),
            "#7 Rossi とのペース: +0.125 s/周（比較 2 周、+ は自分が遅い）· 比較周のベスト差 +0.250 s"
        );
        // Their stop: in and out laps are not pace.
        r.others[0].laps[1].pit = true;
        let v = rival(&r, "7").unwrap();
        assert_eq!((v.pace_s, v.counted, v.best_s), (None, 0, None));
        assert_eq!(
            v.told(),
            "#7 Rossi とのペース: --（比較 0 周、+ は自分が遅い）"
        );
        // A lap without their time is not pace.
        r.others[0].laps[1].pit = false;
        r.others[0].laps[2].time_s = None;
        let v = rival(&r, "7").unwrap();
        assert_eq!((v.pace_s, v.counted), (Some(0.5), 1));
    }

    #[test]
    fn each_lap_tells_the_gaps_to_the_cars_either_side() {
        let mut r = record();
        r.laps = vec![lap(1, 100.0), lap(2, 190.0)];
        let other = |n: &str, laps: Vec<(i32, u32, f64)>| vr_engine::CarLaps {
            car: vr_engine::CarRef {
                idx: 1,
                number: n.into(),
                driver: n.into(),
                class_name: None,
                position: None,
                class_position: None,
            },
            laps: laps
                .into_iter()
                .map(|(lap_n, p, end)| vr_engine::LapRecord {
                    position: Some(p),
                    ..lap(lap_n, end)
                })
                .collect(),
        };
        r.others = vec![
            other("a", vec![(1, 2, 101.0), (2, 1, 188.5)]),
            other("b", vec![(1, 3, 103.0), (2, 3, 192.25)]),
        ];
        let l = log(&r);
        // Lap 1 in the lead (P1): nobody ahead; P2 a second behind.
        assert_eq!((l[0].ahead_s, l[0].behind_s), (None, Some(1.0)));
        // Lap 2 in P2: 1.5 s behind P1, 2.25 s ahead of P3.
        assert_eq!((l[1].ahead_s, l[1].behind_s), (Some(1.5), Some(2.25)));
        assert_eq!(
            (l[1].ahead.as_deref(), l[1].behind.as_deref()),
            (Some("#a a"), Some("#b b"))
        );
        // The result: each car against when the leader crossed the line on
        // that car's last lap, not the game's gap as the cars stopped.
        let row = |car: &vr_engine::CarRef, me: bool, live: Option<f64>| StandingRow {
            car: car.clone(),
            is_player: me,
            laps_completed: Some(2),
            gap_to_leader_s: live,
            interval_s: None,
            last_lap_s: None,
            best_lap_s: None,
            on_pit_road: false,
            rating: None,
            license: None,
            grid_position: None,
            laps_led: None,
            out_reason: None,
        };
        let me = vr_engine::CarRef {
            number: "me".into(),
            ..r.others[0].car.clone()
        };
        let lost = vr_engine::CarRef {
            number: "c".into(),
            ..me.clone()
        };
        r.standings = vec![
            row(&r.others[0].car, false, Some(0.0)),
            row(&me, true, Some(0.005)),
            row(&r.others[1].car, false, Some(0.01)),
            row(&lost, false, Some(9.0)),
        ];
        let at_line: Vec<Option<f64>> = r.standings.iter().map(|s| finish_gap(&r, s)).collect();
        assert_eq!(at_line, [Some(0.0), Some(1.5), Some(3.75), Some(9.0)]);
        // The leader's last lap not kept: the game's gap.
        r.others[0].laps.pop();
        assert_eq!(finish_gap(&r, &r.standings[1]), Some(0.005));
        r.others[0].laps.clear();
        assert_eq!(finish_gap(&r, &r.standings[0]), Some(0.0));
        r.standings.clear();
        let alone = row(&me, true, Some(0.5));
        assert_eq!(finish_gap(&r, &alone), Some(0.5));

        r.laps[1].position = None;
        assert_eq!(log(&r)[1].ahead_s, None);
    }

    #[test]
    fn each_event_goes_to_the_lap_it_happened_on() {
        let mut r = record();
        r.laps = vec![lap(1, 100.0), lap(2, 190.0), lap(3, 280.0)];
        r.laps[0].fuel_used_l = Some(2.5);
        r.events = vec![
            event(50.0, EventKind::FlagRaised { flag: Flag::Green }),
            // A fight: two places gained, one lost back, on the lap.
            event(60.0, EventKind::PositionChanged { from: 4, to: 3 }),
            event(70.0, EventKind::PositionChanged { from: 3, to: 2 }),
            // On the line: still the lap that ends there.
            event(100.0, EventKind::PositionChanged { from: 2, to: 3 }),
            // Lost and won back: nothing to tell.
            event(120.0, EventKind::PositionChanged { from: 3, to: 4 }),
            event(130.0, EventKind::PositionChanged { from: 4, to: 3 }),
            event(
                150.0,
                EventKind::LapCompleted {
                    lap: 1,
                    time_s: None,
                    position: None,
                },
            ),
            // Under the flag of lap 3: a place taken, to be checked.
            event(278.0, EventKind::PositionChanged { from: 3, to: 2 }),
            event(279.0, EventKind::OffTrack { lap: None }),
            // Off after the last lap: told, on no lap of the table.
            event(285.0, EventKind::OffTrack { lap: None }),
            event(
                300.0,
                EventKind::FlagRaised {
                    flag: Flag::Checkered,
                },
            ),
            event(301.0, EventKind::PositionChanged { from: 3, to: 2 }),
        ];
        let l = log(&r);
        assert_eq!(l.len(), 4);
        assert_eq!(l[0].events, ["緑旗", "P4 → P3"]);
        assert!(l[1].events.is_empty() && l[1].pit && !l[1].caution);
        assert_eq!(l[2].events, ["P3 → P2（黄旗中）", "コースアウト"]);
        assert!(l[2].invalid && l[2].caution && l[2].incident);
        assert!(!l[0].incident && !l[0].compromised());
        assert!(l[1].compromised() && !l[1].incident);
        // Any one of them is enough.
        let clean = LapLog {
            pit: false,
            invalid: false,
            caution: false,
            incident: false,
            ..l[0].clone()
        };
        assert!(!clean.compromised());
        for one in [
            LapLog {
                pit: true,
                ..clean.clone()
            },
            LapLog {
                invalid: true,
                ..clean.clone()
            },
            LapLog {
                caution: true,
                ..clean.clone()
            },
            LapLog {
                incident: true,
                ..clean.clone()
            },
        ] {
            assert!(one.compromised(), "{one:?}");
        }
        assert_eq!((l[2].position, l[2].time_s), (Some(3), Some(90.0)));
        assert_eq!(l[0].fuel_used_l, Some(2.5));
        assert_eq!(
            l[3],
            LapLog {
                lap: 4,
                time_s: None,
                position: None,
                pit: false,
                invalid: false,
                caution: false,
                fuel_used_l: None,
                ahead_s: None,
                behind_s: None,
                ahead: None,
                behind: None,
                incident: false,
                events: vec!["コースアウト".into(), "チェッカー".into(), "P3 → P2".into()],
            }
        );
        // No laps at all: what happened is on the first.
        r.laps.clear();
        r.events.truncate(1);
        let l = log(&r);
        assert_eq!((l.len(), l[0].lap), (1, 1));
        r.events.clear();
        assert!(log(&r).is_empty());
    }

    #[test]
    fn gaps_follow_the_laps_that_have_them() {
        let lap = |n, ahead, behind| LapLog {
            lap: n,
            time_s: Some(90.0),
            position: Some(2),
            pit: false,
            invalid: false,
            caution: false,
            fuel_used_l: None,
            ahead_s: ahead,
            behind_s: behind,
            ahead: None,
            behind: None,
            incident: false,
            events: Vec::new(),
        };
        let log = [
            lap(1, Some(1.5), None),
            lap(2, Some(1.25), Some(0.5)),
            lap(3, None, Some(0.75)),
        ];
        assert_eq!(
            gaps(&log),
            [
                vec![vec![(1.0, 1.5), (2.0, 1.25)]],
                vec![vec![(2.0, 0.5), (3.0, 0.75)]]
            ]
        );
        // Past a car, the one ahead is another: a new run. A lap with no
        // gap ends one too.
        let mut log = log.to_vec();
        log[2].ahead_s = Some(2.0);
        log[2].position = Some(1);
        log.push(lap(4, Some(1.0), None));
        log.push(lap(5, Some(0.5), Some(0.25)));
        log[3].position = Some(1);
        log[4].position = Some(1);
        assert_eq!(
            gaps(&log)[0],
            [
                vec![(1.0, 1.5), (2.0, 1.25)],
                vec![(3.0, 2.0), (4.0, 1.0), (5.0, 0.5)]
            ]
        );
        assert_eq!(
            gaps(&log)[1],
            [vec![(2.0, 0.5)], vec![(3.0, 0.75)], vec![(5.0, 0.25)]]
        );
        // In the same place, another car ahead: the cars in front swapped.
        log[3].ahead = Some("#7 X".into());
        log[4].ahead = Some("#7 X".into());
        log[4].behind = Some("#9 Y".into());
        assert_eq!(
            gaps(&log)[0],
            [
                vec![(1.0, 1.5), (2.0, 1.25)],
                vec![(3.0, 2.0)],
                vec![(4.0, 1.0), (5.0, 0.5)]
            ]
        );
    }

    #[test]
    fn a_setup_shows_what_changed_since_the_last_run() {
        let setup = |items: &[(&str, &str)]| Setup {
            name: None,
            modified: None,
            passed_tech: None,
            items: items
                .iter()
                .map(|(p, v)| SetupItem {
                    path: p.to_string(),
                    value: v.to_string(),
                })
                .collect(),
            unavailable: vec![],
        };
        let now = setup(&[
            ("Chassis/Front/ArbBlades", "3"),
            ("Chassis/Rear/WingAngle", "8 deg"),
            ("Brake bias", "56%"),
        ]);
        let was = setup(&[
            ("Chassis/Front/ArbBlades", "3"),
            ("Chassis/Rear/WingAngle", "7 deg"),
        ]);
        let rows = setup_rows(&now, Some(&was));
        assert_eq!(
            rows.iter()
                .map(|r| (
                    r.group.as_str(),
                    r.name.as_str(),
                    r.value.as_str(),
                    r.before.as_deref()
                ))
                .collect::<Vec<_>>(),
            [
                ("Chassis/Front", "ArbBlades", "3", None),
                ("Chassis/Rear", "WingAngle", "8 deg", Some("7 deg")),
                ("", "Brake bias", "56%", Some("--")),
            ]
        );
        assert!(setup_rows(&now, None).iter().all(|r| r.before.is_none()));
        assert_eq!(rows[1].delta.as_deref(), Some("+1 deg"));
        assert_eq!(rows[2].delta, None);
    }

    #[test]
    fn setup_keys_read_as_words() {
        assert_eq!(words("ColdPressure"), "Cold Pressure");
        assert_eq!(words("LeftFront"), "Left Front");
        assert_eq!(words("ARBSetting"), "ARB Setting");
        assert_eq!(words("ARB"), "ARB");
        assert_eq!(words("Brake bias"), "Brake bias");
        assert_eq!(words("Rear2Wing"), "Rear2 Wing");
        assert_eq!(words("aB"), "a B");
        assert_eq!(words(""), "");
    }

    #[test]
    fn setup_keys_read_in_japanese_where_known() {
        assert_eq!(label("ColdPressure"), "冷間空気圧");
        assert_eq!(label("LeftFront"), "左フロント");
        assert_eq!(label("ArbBlades"), "スタビライザーブレード");
        assert_eq!(label("BrakePressureBias"), "ブレーキバランス");
        assert_eq!(label("Brake bias"), "ブレーキバランス");
        assert_eq!(label("LsBump"), "低速バンプ");
        // Unknown words stay, spaced, and sit beside known ones.
        assert_eq!(label("TopSpeedGear"), "Top Speed ギア");
        assert_eq!(label("FrontMasterCylinder"), "フロント Master Cylinder");
        assert_eq!(label("Rear2Wing"), "Rear2 Wing");
        assert_eq!(label(""), "");
    }

    #[test]
    fn a_change_is_told_by_how_far_it_moved() {
        assert_eq!(delta("7 deg", "8 deg").as_deref(), Some("+1 deg"));
        assert_eq!(delta("56.5%", "56.0%").as_deref(), Some("-0.5 pt"));
        assert_eq!(delta("1.65 bar", "1.7 bar").as_deref(), Some("+0.05 bar"));
        assert_eq!(delta("3", "5").as_deref(), Some("+2"));
        assert_eq!(delta("-2", "-2.5").as_deref(), Some("-0.5"));
        assert_eq!(delta("3", "3").as_deref(), Some("+0"));
        assert_eq!(delta("7 deg", "8 mm"), None);
        assert_eq!(delta("--", "8 mm"), None);
        assert_eq!(delta("Soft", "Hard"), None);
        assert_eq!(delta("7", "x"), None);
    }

    #[test]
    fn a_lapped_car_is_laps_down_not_seconds() {
        assert_eq!(gap_text(Some(5), Some(6), Some(1.04)), "+1 周");
        assert_eq!(gap_text(Some(4), Some(6), Some(1.04)), "+2 周");
        assert_eq!(gap_text(Some(6), Some(6), Some(1.04)), "+1.040");
        assert_eq!(gap_text(Some(6), Some(6), Some(0.0004)), "トップ");
        assert_eq!(gap_text(Some(6), Some(6), Some(0.0005)), "+0.001");
        assert_eq!(gap_text(None, Some(6), Some(2.0)), "+2.000");
        assert_eq!(gap_text(Some(5), None, None), "--");
    }

    #[test]
    fn an_adjustment_is_placed_where_on_the_lap_it_was_made() {
        use crate::lap::{LapData, Source};
        let mut r = record();
        r.laps = vec![lap(1, 100.0), lap(2, 190.0)];
        let adj = |t: f64, to: f64| vr_engine::Adjustment {
            session_time_s: t,
            lap: None,
            control: "BB".into(),
            from: 56.5,
            to,
        };
        r.adjustments = vec![
            adj(95.0, 1.0),
            adj(100.0, 2.0),
            adj(130.0, 56.0),
            adj(190.0, 3.0),
            adj(191.0, 4.0),
        ];
        let data = |n: i32| LapData {
            session: "s".into(),
            lap: n,
            time_s: Some(90.0),
            length_m: 900.0,
            source: Source::Lake,
            distance: vec![0.0, 300.0, 600.0, 900.0],
            time: vec![0.0, 30.0, 60.0, 90.0],
            channels: Default::default(),
            x: vec![],
            y: vec![],
        };
        // Lap 2 runs from 100 s to 190 s: 30 s in is 300 m, the line is
        // its end.
        assert_eq!(
            adjustments_on(&r, &data(2)),
            [
                (300.0, "BB 56.5 → 56.0".to_string()),
                (900.0, "BB 56.5 → 3.0".to_string())
            ]
        );
        // Lap 1 began 90 s before it ended: 95 s is 85 s in, the end.
        assert_eq!(
            adjustments_on(&r, &data(1)),
            [
                (900.0, "BB 56.5 → 1.0".to_string()),
                (900.0, "BB 56.5 → 2.0".to_string())
            ]
        );
        // Lap 1 from 10 s: before it is not on it.
        r.adjustments = vec![adj(5.0, 8.0), adj(20.0, 9.0)];
        assert_eq!(
            adjustments_on(&r, &data(1)),
            [(300.0, "BB 56.5 → 9.0".to_string())]
        );
        assert!(adjustments_on(&r, &data(3)).is_empty());
        let mut empty = data(1);
        empty.distance.clear();
        empty.time.clear();
        assert!(
            adjustments_on(&r, &empty).is_empty(),
            "no time into the lap: lap from 100 s"
        );
    }

    #[test]
    fn the_best_lap_is_the_fastest_that_counts() {
        let mut r = record();
        assert_eq!(best_lap(&r), None);
        r.laps = vec![lap(1, 100.0), lap(2, 190.0), lap(3, 280.0)];
        r.laps[0].time_s = Some(95.0);
        r.laps[1].time_s = None;
        // Lap 3 is invalid, lap 1 the first: none counts for pace.
        r.laps[2].time_s = Some(80.0);
        assert_eq!(best_lap(&r), None);
        let mut four = r.clone();
        four.laps.push(lap(4, 370.0));
        four.laps[3].time_s = Some(97.0);
        assert_eq!(best_lap(&four), Some(97.0));
        assert_eq!(best_counted(&four), Some((4, 97.0)));
        four.laps.push(lap(5, 460.0));
        four.laps[4].time_s = Some(96.5);
        assert_eq!(counted_laps(&four), [(4, 97.0), (5, 96.5)]);
        assert_eq!(best_counted(&four), Some((5, 96.5)));
        assert!(counted_laps(&r).is_empty());
        assert_eq!(best_clean(&r), Some(1));
        // A lap in the pits does not count either.
        r.laps[0].pit = true;
        r.laps[2].invalid = false;
        assert_eq!(best_clean(&r), Some(3));
        r.laps[2].pit = true;
        assert_eq!(best_clean(&r), None);
    }

    #[test]
    fn the_previous_run_is_the_same_car_on_the_same_track() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::new(dir.path());
        let run = |id: &str, ms: i64, car: Option<&str>, track: &str, setup: bool| {
            let mut r = record();
            r.id = id.into();
            r.started_ms = ms;
            r.car = car.map(str::to_string);
            r.track = Some(track.into());
            r.setup = setup.then(|| Setup {
                name: Some(id.into()),
                modified: None,
                passed_tech: None,
                items: vec![],
                unavailable: vec![],
            });
            r
        };
        for r in [
            run("20260101-000000-a", 1, Some("GT3"), "Spa", true),
            run("20260102-000000-b", 2, Some("GT3"), "Spa", true),
            run("20260103-000000-c", 3, Some("GT4"), "Spa", true),
            run("20260104-000000-d", 4, Some("GT3"), "Monza", true),
            run("20260105-000000-e", 5, Some("GT3"), "Spa", false),
            run("20260108-000000-h", 8, None, "Spa", true),
            run("20260110-000000-j", 10, Some("GT2"), "Spa", false),
        ] {
            store.save(r).unwrap();
        }
        let now = run("20260106-000000-f", 6, Some("GT3"), "Spa", true);
        assert_eq!(
            previous(&store, &now).map(|r| r.id),
            Some("20260102-000000-b".into())
        );
        let first = run("20260101-000000-a", 1, Some("GT3"), "Spa", true);
        assert_eq!(previous(&store, &first), None, "nothing before");
        assert_eq!(last_run(&store, &first), None);
        let nameless = run("20260109-000000-i", 9, None, "Spa", true);
        assert_eq!(
            previous(&store, &nameless),
            None,
            "an unknown car matches nothing"
        );
        // Every run like it, before or after, with a setup or not, itself
        // left out.
        let like: Vec<String> = runs_like(&store, &now).into_iter().map(|r| r.id).collect();
        assert_eq!(
            like,
            [
                "20260105-000000-e",
                "20260102-000000-b",
                "20260101-000000-a"
            ]
        );
        let ids = |r| -> Vec<String> { runs_like(&store, &r).into_iter().map(|r| r.id).collect() };
        assert_eq!(ids(first), ["20260105-000000-e", "20260102-000000-b"]);
        assert!(ids(nameless).is_empty());
        // The run compared with by default: the last with a setup, else
        // the last at all; nothing after counts.
        let id = |r: Option<SessionRecord>| r.map(|r| r.id);
        assert_eq!(id(last_run(&store, &now)), Some("20260102-000000-b".into()));
        let gt2 = run("20260111-000000-k", 11, Some("GT2"), "Spa", true);
        assert_eq!(previous(&store, &gt2), None);
        assert_eq!(id(last_run(&store, &gt2)), Some("20260110-000000-j".into()));
        let early = run("20260109-000000-x", 9, Some("GT2"), "Spa", true);
        assert_eq!(last_run(&store, &early), None, "only one after it");
        let twin = run("20260110-000000-z", 10, Some("GT2"), "Spa", true);
        assert_eq!(last_run(&store, &twin), None, "begun with it, not before");
    }
}
