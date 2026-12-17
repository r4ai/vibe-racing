//! The garage setup in words, next to the run before it, and the controls
//! turned in the car while it ran (brake bias, traction control).

use serde::Serialize;
use vr_core::Setup;
use vr_engine::SessionRecord;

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
mod tests {
    use vr_core::SetupItem;

    use super::*;
    use crate::race::tests::{lap, record};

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
}
