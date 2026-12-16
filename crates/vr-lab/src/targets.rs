//! What to try next run ("T2 のブレーキを 2 m 奥へ"), kept with the run
//! it was set after, and read back against the next run of the car on the
//! track: did the corner it names get faster, beyond its usual spread?

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::outing::Outing;
use crate::outing::mean;
use crate::report::{Stat, figure, range};
use crate::sheet::Sheet;

const DIR: &str = "targets";

/// Less than this is no change to read, whatever the spread: the times
/// are shown to the thousandth.
pub const TIMED_S: f64 = 0.001;

fn file(dir: &Path, session: &str) -> PathBuf {
    let name: String = session
        .chars()
        .map(|c| {
            // `_` stands in for the rest anyway.
            if c.is_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    dir.join(DIR).join(format!("{name}.txt"))
}

/// The targets set after a session, in the order set; none when none was.
pub fn load(dir: &Path, session: &str) -> Result<Vec<String>, String> {
    let path = file(dir, session);
    match std::fs::read_to_string(&path) {
        Ok(t) => Ok(t
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(str::to_string)
            .collect()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Keeps `targets` as the session's, a line each; with none, the file
/// goes.
pub fn save(dir: &Path, session: &str, targets: &[String]) -> std::io::Result<()> {
    let path = file(dir, session);
    if targets.is_empty() {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let mut out = String::from("# 次の走行の課題。1 行に 1 つ\n");
    for t in targets {
        out.push_str(&t.replace(['\n', '\r'], " "));
        out.push('\n');
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, out)
}

/// The corner a target names, of `names`: the longest name it holds
/// that does not run on into a digit ("T10" is not "T1").
pub fn corner_in(target: &str, names: &[String]) -> Option<usize> {
    names
        .iter()
        .enumerate()
        .filter(|(_, n)| {
            !n.is_empty()
                && target.match_indices(n.as_str()).any(|(i, m)| {
                    !target[i + m.len()..]
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_digit())
                })
        })
        .max_by_key(|(_, n)| n.len())
        .map(|(k, _)| k)
}

/// How a target went, read off the corner it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Faster by more than the corner's spread.
    Faster,
    /// Within the spread: no change to read.
    Same,
    Slower,
}

impl Verdict {
    pub fn label(self) -> &'static str {
        match self {
            Verdict::Faster => "速くなった",
            Verdict::Same => "ばらつきの範囲内",
            Verdict::Slower => "遅くなった",
        }
    }
}

/// What the driver did in a corner, the mean over the counted laps: where
/// the brake went on (metres from the line) and the lowest speed.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Did {
    pub brake_on_m: Option<f64>,
    pub min_kmh: Option<f64>,
}

/// What the driver did in corner `corner` of `sheet`, over its counted
/// laps as `lap` reads them; `None` for a corner the sheet does not have.
pub fn did(
    sheet: &Sheet,
    corner: &str,
    lap: impl Fn(i32) -> Option<crate::lap::LapData>,
) -> Option<Did> {
    let at = range(sheet, Some(corner))?;
    let laps: Vec<crate::lap::LapData> = sheet
        .rows
        .iter()
        .filter(|r| r.clean)
        .filter_map(|r| lap(r.lap))
        .collect();
    let of = |channel: &str, stat| mean(laps.iter().filter_map(|l| figure(l, channel, stat, at)));
    Some(Did {
        brake_on_m: of("brake_pct", Stat::OnAt),
        min_kmh: of("speed_kmh", Stat::Min),
    })
}

/// How what the driver did moved, as told: `ブレーキ 1.8 m 奥・最低速度 +2 km/h`;
/// none where neither was measured both times. Under a metre or a km/h
/// is no move.
pub fn moved(before: &Did, now: &Did) -> Option<String> {
    let mut said = Vec::new();
    if let Some(d) = before.brake_on_m.zip(now.brake_on_m).map(|(b, n)| n - b) {
        said.push(match d {
            d if d >= 1.0 => format!("ブレーキ {d:.0} m 奥"),
            d if d <= -1.0 => format!("ブレーキ {:.0} m 手前", -d),
            _ => "ブレーキ 同じ".to_string(),
        });
    }
    if let Some(d) = before.min_kmh.zip(now.min_kmh).map(|(b, n)| n - b) {
        said.push(if d.abs() < 1.0 {
            "最低速度 同じ".to_string()
        } else {
            format!("最低速度 {d:+.0} km/h")
        });
    }
    (!said.is_empty()).then(|| said.join("・"))
}

/// The channels [`did`] reads.
pub const MEASURED: [&str; 2] = ["brake_pct", "speed_kmh"];

/// Each follow-up's corner measured in both runs' laps, as `lap` reads a
/// session's lap: how the brake point and the lowest speed moved.
pub fn measure(
    before: &Sheet,
    now: &Sheet,
    follow: &mut [FollowUp],
    lap: impl Fn(&str, i32) -> Option<crate::lap::LapData>,
) {
    let read = |s: &Sheet, c: &str| did(s, c, |n| lap(&s.session, n));
    for f in follow {
        let Some(c) = f.corner.clone() else { continue };
        f.moved = read(before, &c)
            .zip(read(now, &c))
            .and_then(|(b, n)| moved(&b, &n));
    }
}

/// A target read against the next run.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FollowUp {
    pub target: String,
    /// The corner it names, and its mean time over the counted laps of
    /// the run it was set after and of this one.
    pub corner: Option<String>,
    pub before_s: Option<f64>,
    pub now_s: Option<f64>,
    pub verdict: Option<Verdict>,
    /// How what the driver did there moved ([`moved`]), once measured.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub moved: Option<String>,
}

/// Each target set after `before`, read against `now`: the corner it
/// names, its mean time then and now, and whether it moved beyond
/// `spread` (the corner's spread this run, seconds; none reads any change
/// as one).
pub fn follow(
    targets: &[String],
    names: &[String],
    before: &Outing,
    now: &Outing,
    spread: &[Option<f64>],
) -> Vec<FollowUp> {
    targets
        .iter()
        .map(|t| {
            let k = corner_in(t, names);
            let at = |o: &Outing| k.and_then(|k| o.corners_s.get(k).copied().flatten());
            let (b, n) = (at(before), at(now));
            let verdict = b.zip(n).map(|(b, n)| {
                let d = n - b;
                let s = k
                    .and_then(|k| spread.get(k).copied().flatten())
                    .unwrap_or(0.0);
                if d.abs() <= s || d.abs() < TIMED_S {
                    Verdict::Same
                } else if d.is_sign_negative() {
                    Verdict::Faster
                } else {
                    Verdict::Slower
                }
            });
            FollowUp {
                target: t.clone(),
                corner: k.map(|k| names[k].clone()),
                before_s: b,
                now_s: n,
                verdict,
                moved: None,
            }
        })
        .collect()
}

/// A change of time to the thousandth, signed; none shown as `0.000`.
pub fn signed(d: f64) -> String {
    let t = format!("{d:+.3}");
    if t[1..].trim_matches(['0', '.']).is_empty() {
        "0.000".into()
    } else {
        t
    }
}

impl FollowUp {
    /// As told: "T2 のブレーキを 2 m 奥へ → T2 8.979 → 8.950 s（-0.029）速くなった".
    pub fn told(&self) -> String {
        match (&self.corner, self.before_s, self.now_s, self.verdict) {
            (Some(c), Some(b), Some(n), Some(v)) => format!(
                "{} → {c} {b:.3} → {n:.3} s（{}）{}{}",
                self.target,
                signed(n - b),
                v.label(),
                self.moved
                    .as_ref()
                    .map_or(String::new(), |m| format!("（{m}）"))
            ),
            (Some(c), ..) => format!("{} → {c} の時間なし", self.target),
            _ => format!("{} → コーナーの名前なし", self.target),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Vec<String> {
        ["T1", "T2", "T10"].map(String::from).to_vec()
    }

    #[test]
    fn a_target_names_its_corner() {
        let n = names();
        assert_eq!(corner_in("T2 のブレーキを 2 m 奥へ", &n), Some(1));
        assert_eq!(corner_in("T10 の立ち上がり", &n), Some(2));
        assert_eq!(corner_in("T1の進入", &n), Some(0));
        assert_eq!(corner_in("出口の T1、T10", &n), Some(2), "the longest");
        assert_eq!(corner_in("T12 を詰める", &n), None);
        assert_eq!(corner_in("ブレーキを奥へ", &n), None);
        assert_eq!(corner_in("T1", &[String::new()]), None);
    }

    #[test]
    fn the_targets_of_a_session_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path(), "s/1"), Ok(Vec::new()));
        let t = vec!["T2 を奥へ".to_string(), "T5\n早めに".into()];
        save(dir.path(), "s/1", &t).unwrap();
        let path = dir.path().join("targets/s_1.txt");
        assert!(std::fs::read_to_string(&path).unwrap().starts_with("# "));
        assert_eq!(
            load(dir.path(), "s/1"),
            Ok(vec!["T2 を奥へ".to_string(), "T5 早めに".into()])
        );
        save(dir.path(), "s/1", &[]).unwrap();
        assert!(!path.exists());
        save(dir.path(), "s/1", &[]).unwrap();
        // Named as the session, where a file name can be.
        save(dir.path(), "20260101-race_1", &t).unwrap();
        assert!(dir.path().join("targets/20260101-race_1.txt").exists());
        // A folder where the file should be: told where.
        std::fs::create_dir_all(&path).unwrap();
        assert!(
            save(dir.path(), "s/1", &[]).is_err(),
            "not a file to take away"
        );
        assert!(load(dir.path(), "s/1").unwrap_err().contains("s_1.txt"));
    }

    #[test]
    fn what_the_driver_did_in_a_corner_is_read_off_the_counted_laps() {
        use crate::lap::{LapData, Source};
        use std::collections::BTreeMap;
        let rows = (1..=3)
            .map(|n| crate::sheet::row(&crate::race::tests::lap(n, 90.0 * f64::from(n)), None, &[]))
            .collect();
        let mut s = crate::sheet::of("s", rows);
        for r in &mut s.rows {
            r.clean = r.lap > 1;
        }
        s.corner_names = vec!["T1".into(), "T2".into()];
        s.corner_starts = vec![0.0, 0.5];
        // On lap n the brake goes on at 100 + n m, the speed down to 60 + n.
        let data = |n: i32| {
            let f = f64::from(n);
            Some(LapData {
                session: "s".into(),
                lap: n,
                time_s: Some(90.0),
                length_m: 400.0,
                source: Source::Lake,
                distance: vec![0.0, 100.0 + f, 150.0, 250.0, 400.0],
                time: vec![0.0, 10.0, 20.0, 30.0, 40.0],
                channels: BTreeMap::from([
                    ("brake_pct".to_string(), vec![0.0, 80.0, 0.0, 90.0, 0.0]),
                    (
                        "speed_kmh".to_string(),
                        vec![200.0, 150.0, 60.0 + f, 50.0, 200.0],
                    ),
                ]),
                x: Vec::new(),
                y: Vec::new(),
            })
        };
        // Laps 2 and 3 count: the means of theirs, in T1 only.
        let d = did(&s, "T1", data).unwrap();
        assert_eq!(
            d,
            Did {
                brake_on_m: Some(102.5),
                min_kmh: Some(62.5)
            }
        );
        assert_eq!(did(&s, "T9", data), None);
        assert_eq!(did(&s, "T1", |_| None), Some(Did::default()));
        // As told: whole metres and km/h; under one, the same.
        let at = |b: f64, v: f64| Did {
            brake_on_m: Some(b),
            min_kmh: Some(v),
        };
        assert_eq!(
            moved(&at(100.0, 60.0), &at(102.0, 61.0)).as_deref(),
            Some("ブレーキ 2 m 奥・最低速度 +1 km/h")
        );
        assert_eq!(
            moved(&at(100.0, 60.0), &at(99.0, 59.0)).as_deref(),
            Some("ブレーキ 1 m 手前・最低速度 -1 km/h")
        );
        assert_eq!(
            moved(&at(100.0, 60.0), &at(100.5, 59.5)).as_deref(),
            Some("ブレーキ 同じ・最低速度 同じ")
        );
        assert_eq!(
            moved(&at(100.0, 60.0), &at(99.5, 60.5)).as_deref(),
            Some("ブレーキ 同じ・最低速度 同じ")
        );
        let speed = Did {
            brake_on_m: None,
            min_kmh: Some(60.0),
        };
        assert_eq!(
            moved(&speed, &at(1.0, 63.0)).as_deref(),
            Some("最低速度 +3 km/h")
        );
        let brake = Did {
            brake_on_m: Some(1.0),
            min_kmh: None,
        };
        assert_eq!(
            moved(&brake, &at(4.0, 63.0)).as_deref(),
            Some("ブレーキ 3 m 奥")
        );
        assert_eq!(moved(&Did::default(), &at(1.0, 1.0)), None);

        // Measured for each follow-up that names a corner: the run after
        // braking 3 m deeper.
        let mut later = s.clone();
        later.session = "t".into();
        let mut f = follow(
            &["T1 を奥へ".to_string(), "全体".to_string()],
            &s.corner_names,
            &crate::outing::outing(&s),
            &crate::outing::outing(&later),
            &[],
        );
        measure(&s, &later, &mut f, |session, n| {
            let mut d = data(n)?;
            if session == "t" {
                d.distance[1] += 3.0;
            }
            Some(d)
        });
        assert_eq!(
            f[0].moved.as_deref(),
            Some("ブレーキ 3 m 奥・最低速度 同じ")
        );
        assert_eq!(f[1].moved, None);
    }

    fn run(corners: Vec<Option<f64>>) -> Outing {
        Outing {
            session: "s".into(),
            laps: 5,
            best_s: None,
            best_of_s: None,
            fade_s: None,
            spread_s: None,
            corners_s: corners,
            corner_spread_s: Vec::new(),
            tyres_c: None,
            pressures_kpa: None,
            air_c: None,
            track_c: None,
            fuel_l: None,
        }
    }

    #[test]
    fn a_target_is_read_against_the_next_run() {
        let before = run(vec![Some(10.0), Some(9.0), Some(20.0)]);
        let now = run(vec![Some(9.9), Some(9.05), Some(19.75)]);
        let t: Vec<String> = ["T1 を奥へ", "T2 を早めに", "T10 で踏む", "ブレーキ"]
            .map(String::from)
            .to_vec();
        let spread = [Some(0.05), Some(0.02), Some(0.25)];
        let f = follow(&t, &names(), &before, &now, &spread);
        let v: Vec<Option<Verdict>> = f.iter().map(|f| f.verdict).collect();
        assert_eq!(
            v,
            [
                Some(Verdict::Faster),
                Some(Verdict::Slower),
                Some(Verdict::Same),
                None
            ]
        );
        assert_eq!(f[0].corner.as_deref(), Some("T1"));
        assert_eq!((f[0].before_s, f[0].now_s), (Some(10.0), Some(9.9)));
        assert_eq!(
            f[0].told(),
            "T1 を奥へ → T1 10.000 → 9.900 s（-0.100）速くなった"
        );
        assert_eq!(
            f[2].told(),
            "T10 で踏む → T10 20.000 → 19.750 s（-0.250）ばらつきの範囲内"
        );
        assert_eq!(f[3].told(), "ブレーキ → コーナーの名前なし");
        let mut said = f[0].clone();
        said.moved = Some("ブレーキ 2 m 奥".into());
        assert_eq!(
            said.told(),
            "T1 を奥へ → T1 10.000 → 9.900 s（-0.100）速くなった（ブレーキ 2 m 奥）"
        );
        // Exactly the spread: within it. No spread known: any change counts.
        let f = follow(
            &t[..1],
            &names(),
            &before,
            &run(vec![Some(9.5)]),
            &[Some(0.5)],
        );
        assert_eq!(f[0].verdict, Some(Verdict::Same));
        let f = follow(&t[..1], &names(), &before, &run(vec![Some(9.99)]), &[]);
        assert_eq!(f[0].verdict, Some(Verdict::Faster));
        let f = follow(&t[..1], &names(), &before, &run(vec![Some(10.0)]), &[]);
        assert_eq!(f[0].verdict, Some(Verdict::Same));
        // Under a thousandth: none to read, a thousandth is one.
        let zero = run(vec![Some(0.0)]);
        let f = follow(&t[..1], &names(), &zero, &run(vec![Some(0.0009)]), &[]);
        assert_eq!(f[0].verdict, Some(Verdict::Same));
        assert_eq!(
            f[0].told(),
            "T1 を奥へ → T1 0.000 → 0.001 s（+0.001）ばらつきの範囲内"
        );
        let f = follow(&t[..1], &names(), &zero, &run(vec![Some(TIMED_S)]), &[]);
        assert_eq!(f[0].verdict, Some(Verdict::Slower));
        let f = follow(&t[..1], &names(), &zero, &run(vec![Some(-0.0004)]), &[]);
        assert_eq!(
            f[0].told(),
            "T1 を奥へ → T1 0.000 → -0.000 s（0.000）ばらつきの範囲内"
        );
        // The corner without a time now.
        let f = follow(&t[..1], &names(), &before, &run(vec![None]), &[]);
        assert_eq!(f[0].verdict, None);
        assert_eq!(f[0].told(), "T1 を奥へ → T1 の時間なし");
        assert_eq!(signed(0.0004), "0.000");
        assert_eq!(signed(-0.0006), "-0.001");
        assert_eq!(signed(0.25), "+0.250");
        assert_eq!(signed(-10.0), "-10.000");
        let labels: Vec<&str> = [Verdict::Faster, Verdict::Same, Verdict::Slower]
            .map(Verdict::label)
            .to_vec();
        assert_eq!(labels, ["速くなった", "ばらつきの範囲内", "遅くなった"]);
    }
}
