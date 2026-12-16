//! Runs of the same car on the same track side by side: what a test day
//! asks after a change ("did the wing help, and where?"). Each run reduced
//! to the same few figures from its run sheet, the laps that count only.

use serde::Serialize;

use crate::sheet::{Sheet, SheetRow};
use crate::targets::Verdict;

/// How many of a run's best counted laps its usual pace is read from.
pub const BEST_OF: usize = 3;

/// One run, read off its sheet.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Outing {
    pub session: String,
    /// Laps that count for pace ([`crate::sheet::counts`]).
    pub laps: usize,
    pub best_s: Option<f64>,
    /// Mean of the [`BEST_OF`] best counted laps: the pace, less luck than
    /// one lap.
    pub best_of_s: Option<f64>,
    /// Seconds a lap the tyres cost, fuel put back
    /// ([`crate::pace::Pace::fade_s`]).
    pub fade_s: Option<f64>,
    /// How far the counted laps stray from their line.
    pub spread_s: Option<f64>,
    /// Mean over the counted laps of each corner's time, as the sheet's
    /// corner columns; empty on a track without named corners.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub corners_s: Vec<Option<f64>>,
    /// How far each corner's time strays lap to lap
    /// ([`crate::pace::corner_spread`]); empty under
    /// [`crate::pace::SPREAD_LAPS`] laps.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub corner_spread_s: Vec<Option<f64>>,
    /// Mean tyre temperatures (left front, right front, left rear, right
    /// rear) and pressures over the counted laps.
    pub tyres_c: Option<[f64; 4]>,
    pub pressures_kpa: Option<[f64; 4]>,
    /// Air and track temperature as the run ended ([`Sheet::air_c`]).
    pub air_c: Option<f64>,
    pub track_c: Option<f64>,
    /// Fuel aboard, the mean over the counted laps: the load the pace was
    /// set with.
    pub fuel_l: Option<f64>,
}

pub(crate) fn mean(v: impl Iterator<Item = f64>) -> Option<f64> {
    let (n, sum) = v.fold((0usize, 0.0), |(n, s), x| (n + 1, s + x));
    (n > 0).then(|| sum / n as f64)
}

fn wheels(rows: &[&SheetRow], f: impl Fn(&SheetRow) -> Option<[f64; 4]>) -> Option<[f64; 4]> {
    let all: Vec<[f64; 4]> = rows.iter().filter_map(|r| f(r)).collect();
    if all.is_empty() {
        return None;
    }
    let mut out = [0.0; 4];
    for (k, o) in out.iter_mut().enumerate() {
        *o = all.iter().map(|w| w[k]).sum::<f64>() / all.len() as f64;
    }
    Some(out)
}

/// The run of a sheet in its few figures.
pub fn outing(s: &Sheet) -> Outing {
    let counted: Vec<&SheetRow> = s.rows.iter().filter(|r| r.clean).collect();
    let mut times: Vec<f64> = counted.iter().filter_map(|r| r.time_s).collect();
    times.sort_by(f64::total_cmp);
    let best_of = (times.len() >= BEST_OF).then(|| mean(times.iter().take(BEST_OF).copied()));
    let pace = crate::pace::pace(&s.rows);
    let corners_s = (0..s.corner_names.len())
        .map(|k| {
            mean(
                counted
                    .iter()
                    .filter_map(|r| r.corners.get(k).copied().flatten()),
            )
        })
        .collect();
    Outing {
        session: s.session.clone(),
        laps: counted.len(),
        best_s: times.first().copied(),
        best_of_s: best_of.flatten(),
        fade_s: pace.as_ref().and_then(|p| p.fade_s),
        spread_s: pace.as_ref().map(|p| p.spread_s),
        corners_s,
        corner_spread_s: crate::pace::corner_spread(&s.rows),
        tyres_c: wheels(&counted, |r| r.tyres_c),
        pressures_kpa: wheels(&counted, |r| r.pressures_kpa),
        air_c: s.air_c,
        track_c: s.track_c,
        fuel_l: mean(counted.iter().filter_map(|r| r.fuel_l)),
    }
}

/// A line of the comparison: what, its unit, and each run's figure.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Line {
    pub label: String,
    pub unit: &'static str,
    pub values: Vec<Option<f64>>,
    /// Places it is written to.
    pub places: usize,
    /// Lower is better (times): the best of the line is marked.
    pub lower_better: bool,
    /// How far the figure strays lap to lap in the runs, the most of
    /// them: a difference inside it is not read as one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub noise: Option<f64>,
}

impl Line {
    /// Run `to` less run `from`, as the figures are written: two values
    /// that read the same differ by nothing.
    pub fn diff(&self, from: usize, to: usize) -> Option<f64> {
        let scale = 10f64.powi(self.places as i32);
        let at = |k: usize| {
            self.values
                .get(k)
                .copied()
                .flatten()
                .map(|v| (v * scale).round())
        };
        Some((at(to)? - at(from)?) / scale)
    }

    /// What the change from run `from` to run `to` says, for a time:
    /// inside the noise, or too small to write, [`Verdict::Same`].
    pub fn verdict(&self, from: usize, to: usize) -> Option<Verdict> {
        if !self.lower_better {
            return None;
        }
        let d = self.diff(from, to)?;
        // Nothing, or no more than the noise: the same. Past it, the sign.
        Some(if d.abs() <= self.noise.unwrap_or(0.0) {
            Verdict::Same
        } else if d.is_sign_negative() {
            Verdict::Faster
        } else {
            Verdict::Slower
        })
    }
}

fn most(v: impl Iterator<Item = Option<f64>>) -> Option<f64> {
    v.flatten().max_by(f64::total_cmp)
}

/// The runs side by side, a line a figure: the pace first, the
/// conditions it was set in, then each
/// corner (named by `corners`, when every run has them), then the tyres.
pub fn lines(runs: &[Outing], corners: &[String]) -> Vec<Line> {
    let line = |label: &str, unit, places, lower_better, f: &dyn Fn(&Outing) -> Option<f64>| Line {
        label: label.to_string(),
        unit,
        values: runs.iter().map(f).collect(),
        places,
        lower_better,
        noise: None,
    };
    let lap_noise = most(runs.iter().map(|o| o.spread_s));
    let mut out = vec![
        line("有効周", "", 0, false, &|o| Some(o.laps as f64)),
        Line {
            noise: lap_noise,
            ..line("ベスト", "s", 3, true, &|o| o.best_s)
        },
        Line {
            noise: lap_noise,
            ..line("上位3周の平均", "s", 3, true, &|o| o.best_of_s)
        },
        line("タイヤのたれ", "s/周", 2, true, &|o| o.fade_s),
        line("ばらつき σ", "s", 2, true, &|o| o.spread_s),
        line("気温", "°C", 0, false, &|o| o.air_c),
        line("路面温度", "°C", 0, false, &|o| o.track_c),
        line("燃料（平均）", "L", 1, false, &|o| o.fuel_l),
    ];
    for (k, name) in corners.iter().enumerate() {
        out.push(Line {
            noise: most(
                runs.iter()
                    .map(|o| o.corner_spread_s.get(k).copied().flatten()),
            ),
            ..line(name, "s", 3, true, &|o| {
                o.corners_s.get(k).copied().flatten()
            })
        });
    }
    let wheel_names = ["左前", "右前", "左後", "右後"];
    for (k, w) in wheel_names.iter().enumerate() {
        out.push(line(
            &format!("タイヤ中央温度 {w}"),
            "°C",
            0,
            false,
            &|o| o.tyres_c.map(|t| t[k]),
        ));
    }
    for (k, w) in wheel_names.iter().enumerate() {
        out.push(line(&format!("空気圧 {w}"), "kPa", 0, false, &|o| {
            o.pressures_kpa.map(|t| t[k])
        }));
    }
    // A line no run has says nothing.
    out.retain(|l| l.values.iter().any(Option::is_some));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(lap: i32, time_s: Option<f64>, clean: bool) -> SheetRow {
        SheetRow {
            lap,
            time_s,
            gap_s: None,
            sectors: vec![],
            corners: vec![time_s.map(|t| t / 3.0), None],
            bends: vec![],
            top_kmh: None,
            min_kmh: None,
            full_throttle: None,
            braking: None,
            coasting: None,
            fuel_l: Some(60.0 - f64::from(lap)),
            tyres_c: Some([80.0 + f64::from(lap), 80.0, 70.0, 70.0]),
            pressures_kpa: None,
            slides_m: None,
            slid_most: None,
            pit: false,
            invalid: false,
            caution: false,
            incident: false,
            first: false,
            clean,
        }
    }

    fn sheet(rows: Vec<SheetRow>) -> Sheet {
        Sheet {
            session: "s".into(),
            rows,
            best_s: None,
            sector_starts: vec![],
            game_sectors: false,
            best_sectors: vec![],
            ideal_s: None,
            corner_names: vec!["T1".into(), "T2".into()],
            corner_starts: vec![0.0, 0.5],
            best_corners: vec![],
            bend_spans: vec![],
            best_bends: vec![],
            air_c: None,
            track_c: None,
            stops: Vec::new(),
            ideal_by_corner_s: None,
        }
    }

    #[test]
    fn a_run_is_read_off_its_counted_laps() {
        let s = sheet(vec![
            row(1, Some(80.0), false),
            row(2, Some(93.0), true),
            row(3, Some(90.0), true),
            row(4, Some(91.0), true),
            row(5, Some(96.0), true),
            row(6, None, true),
        ]);
        let o = outing(&s);
        assert_eq!(o.session, "s");
        assert_eq!(o.laps, 5);
        // The first lap does not count, however fast.
        assert_eq!(o.best_s, Some(90.0));
        assert_eq!(o.best_of_s, Some(91.333_333_333_333_33));
        assert_eq!(o.corners_s, [Some(92.5 / 3.0), None]);
        assert_eq!(o.tyres_c, Some([84.0, 80.0, 70.0, 70.0]));
        assert_eq!(o.pressures_kpa, None);
        // The load of the counted laps, not of the first.
        assert_eq!(o.fuel_l, Some(56.0));
        assert_eq!((o.air_c, o.track_c), (None, None));
        let mut warm = s.clone();
        (warm.air_c, warm.track_c) = (Some(21.0), Some(34.0));
        let w = outing(&warm);
        assert_eq!((w.air_c, w.track_c), (Some(21.0), Some(34.0)));
        // Four timed laps: a pace line through them.
        let p = crate::pace::pace(&s.rows).unwrap();
        assert_eq!(o.fade_s, p.fade_s);
        assert_eq!(o.spread_s, Some(p.spread_s));
        // Fewer than three counted laps: no mean of three.
        let short = outing(&sheet(vec![
            row(2, Some(93.0), true),
            row(3, Some(90.0), true),
        ]));
        assert_eq!(short.best_of_s, None);
        assert_eq!(short.best_s, Some(90.0));
        let none = outing(&sheet(vec![row(1, Some(80.0), false)]));
        assert_eq!((none.laps, none.best_s, none.tyres_c), (0, None, None));
        assert_eq!(none.corners_s, [None, None]);
    }

    #[test]
    fn a_change_inside_the_spread_is_not_read_as_one() {
        let a = outing(&sheet(vec![
            row(2, Some(93.0), true),
            row(3, Some(90.0), true),
            row(4, Some(91.0), true),
        ]));
        let mut b = a.clone();
        (b.best_s, b.best_of_s) = (Some(89.5), Some(91.5));
        (b.spread_s, b.corner_spread_s) = (Some(0.25), vec![Some(0.5), None]);
        b.corners_s = vec![Some(29.4), None];
        let mut a2 = a.clone();
        (a2.spread_s, a2.corner_spread_s) = (Some(0.5), vec![Some(0.25), None]);
        a2.corners_s = vec![Some(30.0), None];
        let l = lines(&[a2, b], &["T1".into(), "T2".into()]);
        let get = |name: &str| l.iter().find(|l| l.label == name).unwrap();
        // The most of the two runs' spreads.
        assert_eq!(get("ベスト").noise, Some(0.5));
        assert_eq!(get("T1").noise, Some(0.5));
        assert_eq!(get("有効周").noise, None);
        // Half a second faster: at the spread, inside it.
        assert_eq!(get("ベスト").verdict(0, 1), Some(Verdict::Same));
        assert_eq!(get("ベスト").verdict(1, 0), Some(Verdict::Same));
        // 0.6 s past a spread of 0.5: read, either way.
        assert_eq!(get("T1").verdict(0, 1), Some(Verdict::Faster));
        assert_eq!(get("T1").verdict(1, 0), Some(Verdict::Slower));
        // Not a time: no verdict; a run without the figure, none.
        assert_eq!(get("有効周").verdict(0, 1), None);
        assert_eq!(get("ベスト").verdict(0, 2), None);
        let mut gone = get("ベスト").clone();
        gone.values[0] = None;
        assert_eq!(gone.verdict(0, 1), None);
        // No noise: what reads the same is the same, a thousandth a change.
        let mut fine = get("ベスト").clone();
        fine.noise = None;
        fine.values = vec![Some(90.0), Some(90.0004)];
        assert_eq!(fine.verdict(0, 1), Some(Verdict::Same));
        assert_eq!(fine.diff(0, 1), Some(0.0));
        fine.values = vec![Some(90.0), Some(90.002)];
        assert_eq!(fine.verdict(0, 1), Some(Verdict::Slower));
        assert_eq!(fine.diff(0, 1), Some(0.002));
        assert_eq!(fine.diff(1, 0), Some(-0.002));
        // 3.0805 and 3.0814 both read 3.081.
        fine.values = vec![Some(3.0806), Some(3.0814)];
        assert_eq!(fine.diff(0, 1), Some(0.0));
        fine.noise = Some(0.002);
        assert_eq!(fine.verdict(0, 1), Some(Verdict::Same));
    }

    #[test]
    fn runs_side_by_side_a_line_a_figure() {
        let a = outing(&sheet(vec![
            row(2, Some(93.0), true),
            row(3, Some(90.0), true),
            row(4, Some(91.0), true),
        ]));
        let mut b = a.clone();
        b.best_s = Some(89.5);
        b.tyres_c = None;
        b.air_c = Some(21.0);
        let l = lines(&[a, b], &["T1".into(), "T2".into()]);
        let labels: Vec<&str> = l.iter().map(|l| l.label.as_str()).collect();
        // No pressures, no T2 time, no track temperature: left out.
        assert_eq!(
            labels,
            [
                "有効周",
                "ベスト",
                "上位3周の平均",
                "タイヤのたれ",
                "ばらつき σ",
                "気温",
                "燃料（平均）",
                "T1",
                "タイヤ中央温度 左前",
                "タイヤ中央温度 右前",
                "タイヤ中央温度 左後",
                "タイヤ中央温度 右後"
            ]
        );
        assert_eq!(l[0].values, [Some(3.0), Some(3.0)]);
        assert_eq!(l[1].values, [Some(90.0), Some(89.5)]);
        assert!(l[1].lower_better);
        assert!(!l[0].lower_better);
        assert_eq!((l[1].unit, l[1].places), ("s", 3));
        assert_eq!(l[5].values, [None, Some(21.0)]);
        assert_eq!((l[5].unit, l[5].places), ("°C", 0));
        assert_eq!(l[6].values, [Some(57.0), Some(57.0)]);
        assert_eq!((l[6].unit, l[6].places), ("L", 1));
        assert!(!l[6].lower_better);
        assert_eq!(l[8].values, [Some(83.0), None]);
        assert_eq!(l[8].unit, "°C");
    }
}
