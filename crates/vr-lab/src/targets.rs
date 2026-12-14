//! What to try next run ("T2 のブレーキを 2 m 奥へ"), kept with the run
//! it was set after, and read back against the next run of the car on the
//! track: did the corner it names get faster, beyond its usual spread?

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::outing::Outing;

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
                } else if d < 0.0 {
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
                "{} → {c} {b:.3} → {n:.3} s（{}）{}",
                self.target,
                signed(n - b),
                v.label()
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

    fn run(corners: Vec<Option<f64>>) -> Outing {
        Outing {
            session: "s".into(),
            laps: 5,
            best_s: None,
            best_of_s: None,
            fade_s: None,
            spread_s: None,
            corners_s: corners,
            tyres_c: None,
            pressures_kpa: None,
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
