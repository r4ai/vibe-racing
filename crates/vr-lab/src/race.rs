//! A session as it went: each lap with its position and what happened on
//! it (flags, places won and lost, the pits, incidents), and the garage
//! setup next to the one run before with the same car and track. What the
//! browser page showed before the studio, now for the studio and `vr lab`.

use serde::Serialize;
use vr_core::{Flag, Setup};
use vr_engine::SessionRecord;
use vr_engine::render::fmt_lap;
use vr_engine::{Event, EventKind};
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
    pub events: Vec<String>,
}

/// A flag by its name on a Japanese timing screen.
pub fn flag_name(f: Flag) -> String {
    match f {
        Flag::Green => "緑旗".into(),
        Flag::Yellow => "黄旗".into(),
        Flag::YellowWaving => "黄旗（振動）".into(),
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
        EventKind::SessionChanged { .. }
        | EventKind::PhaseChanged { .. }
        | EventKind::LapCompleted { .. }
        | EventKind::FlagCleared { .. } => return None,
        EventKind::FlagRaised { flag } => flag_name(*flag),
        EventKind::PositionChanged { from, to } => format!("P{from} → P{to}"),
        EventKind::PersonalBest { time_s, .. } => format!("自己ベスト {}", fmt_lap(*time_s)),
        EventKind::PitEntry { is_player, .. } if *is_player => "ピットイン".into(),
        EventKind::PitExit { is_player, .. } if *is_player => "ピットアウト".into(),
        EventKind::PitEntry { .. } | EventKind::PitExit { .. } => return None,
        EventKind::Incident { added, total, .. } => {
            format!("インシデント +{added}（計 {total}）")
        }
        EventKind::FuelLow { laps } => format!("燃料 あと {laps:.1} 周"),
        EventKind::OffTrack { .. } => "コースアウト".into(),
        EventKind::Adjustment { control, from, to } => format!("{control} {from} → {to}"),
        EventKind::PartDamage { part, pct, .. } => format!("損傷 {part} {pct:.0}%"),
        EventKind::RaceStart { from, to } if from == to => format!("スタート P{from} を守る"),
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
        // The radio's running commentary (gaps, traffic, temperatures,
        // pace): told live, noise afterwards.
        _ => return None,
    })
}

/// The player's laps with the events of each: an event belongs to the lap
/// that ends at or after it. Events after the last lap make a lap of their
/// own, still running.
pub fn log(r: &SessionRecord) -> Vec<LapLog> {
    let mut laps: Vec<LapLog> = r
        .laps
        .iter()
        .map(|l| LapLog {
            lap: l.lap,
            time_s: l.time_s,
            position: l.position,
            pit: l.pit,
            invalid: l.invalid,
            caution: l.caution,
            events: Vec::new(),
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
        let into = if i < laps.len() {
            &mut laps[i].events
        } else {
            &mut running
        };
        if from == to {
            into.remove(at);
        } else {
            into[at] = format!("P{from} → P{to}");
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
            events: running,
        });
    }
    laps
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
}

/// The items of `now`, each with what `before` had where it differs.
pub fn setup_rows(now: &Setup, before: Option<&Setup>) -> Vec<SetupRow> {
    now.items
        .iter()
        .map(|i| {
            let (group, name) = i.path.rsplit_once('/').unwrap_or(("", &i.path));
            let was = before.map(|b| b.items.iter().find(|o| o.path == i.path));
            SetupRow {
                group: group.to_string(),
                name: name.to_string(),
                value: i.value.clone(),
                before: match was {
                    Some(Some(o)) if o.value != i.value => Some(o.value.clone()),
                    Some(None) => Some("--".into()),
                    _ => None,
                },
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

#[cfg(test)]
mod tests {
    use vr_core::SetupItem;
    use vr_engine::LapRecord;

    use super::*;

    fn record() -> SessionRecord {
        SessionRecord {
            id: "s".into(),
            game: "synthetic".into(),
            started_ms: 0,
            updated_ms: 0,
            duration_s: 0.0,
            kind: vr_core::SessionKind::Race,
            track: None,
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

    fn lap(n: i32, end: f64) -> LapRecord {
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
                Some("インシデント +2（計 4）"),
            ),
            (EventKind::FuelLow { laps: 2.46 }, Some("燃料 あと 2.5 周")),
            (EventKind::OffTrack { lap: Some(2) }, Some("コースアウト")),
            (
                EventKind::Adjustment {
                    control: "brake_bias".into(),
                    from: 56.0,
                    to: 55.5,
                },
                Some("brake_bias 56 → 55.5"),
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
                Some("スタート P4 を守る"),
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
                "黄旗（振動）",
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
    fn each_event_goes_to_the_lap_it_happened_on() {
        let mut r = record();
        r.laps = vec![lap(1, 100.0), lap(2, 190.0), lap(3, 280.0)];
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
            event(279.0, EventKind::OffTrack { lap: None }),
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
        assert_eq!(l[2].events, ["コースアウト"]);
        assert!(l[2].invalid && l[2].caution);
        assert_eq!((l[2].position, l[2].time_s), (Some(3), Some(90.0)));
        assert_eq!(
            l[3],
            LapLog {
                lap: 4,
                time_s: None,
                position: None,
                pit: false,
                invalid: false,
                caution: false,
                events: vec!["チェッカー".into(), "P3 → P2".into()],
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
        let nameless = run("20260109-000000-i", 9, None, "Spa", true);
        assert_eq!(
            previous(&store, &nameless),
            None,
            "an unknown car matches nothing"
        );
    }
}
