//! The pace of a run: how steady the clean laps are, and how fast they
//! fade once the fuel burnt off is taken out.
//!
//! A car gets lighter every lap, so the raw lap times hide part of the
//! tyres' fade: the lighter car gains what the tyres lose. Each lap is put
//! back to the fuel of the run's last clean lap, by a stated rate per
//! kilogram, and a line through those times gives the fade of the tyres.
//! What the line does not explain is the driver's spread.

use serde::Serialize;

use crate::sheet::SheetRow;

/// Kilograms in a litre of race fuel.
pub const FUEL_KG_PER_L: f64 = 0.75;
/// Seconds a kilogram costs for each minute of lap: about 0.03 s a kg on
/// a 90 s lap. A rule of thumb for GT and single-seaters; the game's own
/// figure is better when known.
pub const SEC_PER_KG_PER_MIN: f64 = 0.022;
/// Fewest clean laps to draw a line through.
pub const MIN_LAPS: usize = 3;
/// The tyres fade (or the pace rises) when the line moves this many
/// seconds a lap.
pub const FADE_S: f64 = 0.05;
/// The driver is unsteady when the laps sit this far off the line.
pub const SPREAD_S: f64 = 0.3;

/// One lap of the pace.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PaceLap {
    pub lap: i32,
    pub time_s: f64,
    /// Fuel aboard over the last clean lap's, in kilograms.
    pub fuel_kg: Option<f64>,
    /// The time at the last clean lap's fuel.
    pub corrected_s: Option<f64>,
}

/// The pace of a run.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pace {
    pub laps: Vec<PaceLap>,
    /// Seconds a lap the raw times move by.
    pub raw_slope_s: f64,
    /// Seconds a lap the fuel-corrected times move by: the tyres.
    pub fade_s: Option<f64>,
    /// Spread of the laps around the line (standard deviation).
    pub spread_s: f64,
    /// Spread of each sector's times around its own line.
    pub sector_spread_s: Vec<Option<f64>>,
    /// The same for each corner ([`SheetRow::corners`]); empty on a track
    /// without named corners.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub corner_spread_s: Vec<Option<f64>>,
    /// The time a kilogram costs on this lap length.
    pub sec_per_kg: f64,
}

/// A line through points: (slope, intercept), or `None` with fewer than
/// two different x.
pub fn line(points: &[(f64, f64)]) -> Option<(f64, f64)> {
    let n = points.len() as f64;
    let (sx, sy) = points
        .iter()
        .fold((0.0, 0.0), |(a, b), (x, y)| (a + x, b + y));
    let (mx, my) = (sx / n, sy / n);
    let mut sxx = 0.0;
    let mut sxy = 0.0;
    // The distances from the mean add up to zero, so x times them is
    // the same sum as (x - mean) times them, written once.
    for (x, y) in points {
        let dx = x - mx;
        sxx += dx * dx;
        sxy += dx * y;
    }
    if sxx == 0.0 {
        return None;
    }
    let slope = sxy / sxx;
    Some((slope, my - slope * mx))
}

/// How far points sit off their line (standard deviation, n − 2: two
/// numbers were fitted).
pub fn off_line(points: &[(f64, f64)]) -> Option<f64> {
    let (a, b) = line(points)?;
    if points.len() < MIN_LAPS {
        return None;
    }
    let ss: f64 = points.iter().map(|(x, y)| (y - (a * x + b)).powi(2)).sum();
    Some((ss / (points.len() - 2) as f64).sqrt())
}

/// The stints of a session: its rows cut after each stop's in-lap
/// ([`in_lap`]), where the car may have been refuelled and given new tyres.
///
/// [`in_lap`]: crate::race::in_lap
pub fn stints(rows: &[SheetRow]) -> Vec<&[SheetRow]> {
    let mut out = Vec::new();
    let mut from = 0;
    for k in 0..rows.len() {
        if crate::race::in_lap(k, |j| rows[j].pit) {
            out.push(&rows[from..=k]);
            from = k + 1;
        }
    }
    if from < rows.len() {
        out.push(&rows[from..]);
    }
    out
}

/// Counted laps it takes before a corner's spread is read as one.
pub const SPREAD_LAPS: usize = 5;

/// How far each corner's times stray over the counted laps, from
/// [`SPREAD_LAPS`] of them on; empty with fewer.
pub fn corner_spread(rows: &[SheetRow]) -> Vec<Option<f64>> {
    pace(rows)
        .filter(|p| p.laps.len() >= SPREAD_LAPS)
        .map(|p| p.corner_spread_s)
        .unwrap_or_default()
}

/// The pace of the last stint with [`MIN_LAPS`] clean laps (not the first
/// of the session): fuel and tyres only run on within a stint. `None`
/// when no stint has so many.
pub fn pace(rows: &[SheetRow]) -> Option<Pace> {
    stints(rows).into_iter().rev().find_map(stint_pace)
}

/// The laps of a stint that count for pace.
fn counted(rows: &[SheetRow]) -> Vec<&SheetRow> {
    rows.iter()
        .filter(|r| r.clean && !r.first && r.time_s.is_some())
        .collect()
}

/// The pace of one stint; `None` under [`MIN_LAPS`] clean laps.
pub fn stint_pace(rows: &[SheetRow]) -> Option<Pace> {
    let used = counted(rows);
    if used.len() < MIN_LAPS {
        return None;
    }
    let last = used[used.len() - 1].lap;
    let mean_s = used.iter().filter_map(|r| r.time_s).sum::<f64>() / used.len() as f64;
    let sec_per_kg = SEC_PER_KG_PER_MIN * mean_s / 60.0;
    // The fuel burnt from the start of a lap to the start of the last:
    // every lap between, clean or not.
    let fuel_kg = |lap: i32| -> Option<f64> {
        rows.iter()
            .filter(|r| r.lap >= lap && r.lap < last)
            .try_fold(0.0, |kg, r| r.fuel_l.map(|l| kg + l * FUEL_KG_PER_L))
    };
    let laps: Vec<PaceLap> = used
        .iter()
        .map(|r| {
            let time_s = r.time_s.unwrap_or_default();
            let fuel_kg = fuel_kg(r.lap);
            PaceLap {
                lap: r.lap,
                time_s,
                fuel_kg,
                corrected_s: fuel_kg.map(|kg| time_s - kg * sec_per_kg),
            }
        })
        .collect();
    let raw: Vec<(f64, f64)> = laps.iter().map(|l| (f64::from(l.lap), l.time_s)).collect();
    let corrected: Option<Vec<(f64, f64)>> = laps
        .iter()
        .map(|l| l.corrected_s.map(|c| (f64::from(l.lap), c)))
        .collect();
    let (raw_slope_s, _) = line(&raw)?;
    let fade_s = corrected.as_deref().and_then(line).map(|(a, _)| a);
    let spread_s = off_line(&raw)?;
    let sector_spread_s = spreads(&used, |r| &r.sectors);
    let corner_spread_s = spreads(&used, |r| &r.corners);
    Some(Pace {
        laps,
        raw_slope_s,
        fade_s,
        spread_s,
        sector_spread_s,
        corner_spread_s,
        sec_per_kg,
    })
}

/// The spread of each column of `parts` around its own line over the
/// laps; a column a lap has no time in has none.
fn spreads(used: &[&SheetRow], parts: impl Fn(&SheetRow) -> &[Option<f64>]) -> Vec<Option<f64>> {
    let n = used.iter().map(|r| parts(r).len()).min().unwrap_or(0);
    (0..n)
        .map(|i| {
            let points: Option<Vec<(f64, f64)>> = used
                .iter()
                .map(|r| parts(r)[i].map(|s| (f64::from(r.lap), s)))
                .collect();
            off_line(&points?)
        })
        .collect()
}

/// Each stint's counted laps put back to its last lap's fuel
/// ([`stint_pace`]), lap and time: none for a stint under [`MIN_LAPS`].
pub fn corrected(rows: &[SheetRow]) -> Vec<Vec<(i32, f64)>> {
    stints(rows)
        .into_iter()
        .map(|s| {
            stint_pace(s)
                .map(|p| {
                    p.laps
                        .iter()
                        .filter_map(|l| Some((l.lap, l.corrected_s?)))
                        .collect()
                })
                .unwrap_or_default()
        })
        .collect()
}

/// One stint in figures, from its laps that count for pace.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Stint {
    pub first_lap: i32,
    pub last_lap: i32,
    /// Laps that count for pace.
    pub counted: usize,
    pub best_s: Option<f64>,
    pub median_s: Option<f64>,
    /// Seconds a lap the fuel-corrected times move by: the tyres
    /// ([`Pace::fade_s`]); `None` under [`MIN_LAPS`] laps.
    pub fade_s: Option<f64>,
    /// Fuel the stint's laps took, every lap; `None` when none says.
    pub fuel_l: Option<f64>,
    /// Fuel a counted lap of the stint takes, on average: the laps a tank
    /// lasts at race pace. `None` when no counted lap says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fuel_per_lap_l: Option<f64>,
}

/// Each stint of the session in figures, in order.
pub fn stint_figures(rows: &[SheetRow]) -> Vec<Stint> {
    stints(rows)
        .into_iter()
        .map(|s| {
            let mut times: Vec<f64> = counted(s).iter().filter_map(|r| r.time_s).collect();
            times.sort_by(f64::total_cmp);
            let n = times.len();
            let median_s = (n > 0).then(|| (times[(n - 1) / 2] + times[n / 2]) / 2.0);
            let fuel: Vec<f64> = s.iter().filter_map(|r| r.fuel_l).collect();
            let per_lap: Vec<f64> = counted(s).iter().filter_map(|r| r.fuel_l).collect();
            Stint {
                first_lap: s[0].lap,
                last_lap: s[s.len() - 1].lap,
                counted: n,
                best_s: times.first().copied(),
                median_s,
                fade_s: stint_pace(s).and_then(|p| p.fade_s),
                fuel_l: (!fuel.is_empty()).then(|| fuel.iter().sum()),
                fuel_per_lap_l: (!per_lap.is_empty())
                    .then(|| per_lap.iter().sum::<f64>() / per_lap.len() as f64),
            }
        })
        .collect()
}

/// What a stop cost on the clock: its in-lap and out-lap against two laps
/// at the median pace of the stint it ended, or of the stint after it when
/// that one counted no lap. `None` when either lap has no time or neither
/// stint counted a lap.
pub fn stop_lost_s(rows: &[SheetRow], stop: &crate::race::Stop) -> Option<f64> {
    let time = |lap: i32| rows.iter().find(|r| r.lap == lap)?.time_s;
    let stints = stint_figures(rows);
    let k = stints.iter().position(|s| s.last_lap == stop.in_lap)?;
    let pace = stints[k].median_s.or_else(|| stints.get(k + 1)?.median_s)?;
    Some(time(stop.in_lap)? + time(stop.out_lap?)? - 2.0 * pace)
}

/// The sector (from 0) whose times stray most, with its spread.
pub fn loosest(p: &Pace) -> Option<(usize, f64)> {
    p.sector_spread_s
        .iter()
        .enumerate()
        .filter_map(|(i, s)| s.map(|s| (i, s)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
}

/// What the pace says, worst first: the fade of the tyres, then the
/// driver's spread. Each is what was read and, where there is one, what
/// to look at for it.
pub fn reads(p: &Pace) -> Vec<(String, Option<&'static str>)> {
    let mut out = Vec::new();
    if let Some(f) = p.fade_s {
        if f >= FADE_S {
            // The lap times alone, when the fuel hides at least 0.01 s.
            let seen = if ((f - p.raw_slope_s) * 100.0).round() >= 1.0 {
                format!("。見かけは +{:.2} 秒", p.raw_slope_s.max(0.0))
            } else {
                String::new()
            };
            out.push((
                format!("タイヤのたれ 1 周 +{f:.2} 秒（燃料補正後{seen}）"),
                Some("考えられる原因は空気圧・キャンバー・立ち上がりの空転"),
            ));
        } else if f <= -FADE_S {
            out.push((
                format!(
                    "燃料補正後も 1 周 {:.2} 秒ずつ速くなる。路面かタイヤが良くなったか、ドライバーが慣れた",
                    -f
                ),
                None,
            ));
        }
    }
    if p.spread_s >= SPREAD_S {
        let sector = loosest(p).map_or(String::new(), |(i, s)| {
            format!("。一番ばらつくのは S{}（{s:.2} 秒）", i + 1)
        });
        out.push((
            format!("周ごとのばらつき {:.2} 秒{sector}", p.spread_s),
            Some("その区間のブレーキと立ち上がりを周ごとに重ねる"),
        ));
    }
    out
}

/// [`reads`] as sentences: what was read, then what to look at.
pub fn notes(p: &Pace) -> Vec<String> {
    reads(p)
        .into_iter()
        .map(|(read, ask)| match ask {
            Some(a) => format!("{read}。{a}"),
            None => read,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(lap: i32, time: f64, fuel: Option<f64>) -> SheetRow {
        SheetRow {
            lap,
            time_s: Some(time),
            gap_s: None,
            sectors: vec![Some(time / 2.0), Some(time / 2.0)],
            corners: Vec::new(),
            bends: Vec::new(),
            top_kmh: None,
            min_kmh: None,
            full_throttle: None,
            braking: None,
            coasting: None,
            fuel_l: fuel,
            tyres_c: None,
            pressures_kpa: None,
            slides_m: None,
            slid_most: None,
            pit: false,
            invalid: false,
            caution: false,
            incident: false,
            first: lap == 1,
            clean: true,
        }
    }

    #[test]
    fn a_line_through_points() {
        assert_eq!(
            line(&[(1.0, 2.0), (2.0, 4.0), (3.0, 6.0)]),
            Some((2.0, 0.0))
        );
        assert_eq!(line(&[(1.0, 2.0), (1.0, 4.0)]), None);
        assert_eq!(off_line(&[(1.0, 2.0), (2.0, 4.0)]), None);
        // Off by +1, -2, +1 around a flat line at 1.
        let s = off_line(&[(1.0, 2.0), (2.0, -1.0), (3.0, 2.0)]).unwrap();
        assert!((s - 6.0_f64.sqrt()).abs() < 1e-12, "{s}");
        // Five points, three numbers' worth of freedom: 7.2 / 3.
        let five = [(1.0, 0.0), (2.0, 0.0), (3.0, 3.0), (4.0, 0.0), (5.0, 0.0)];
        assert_eq!(line(&five), Some((0.0, 0.6)));
        let s = off_line(&five).unwrap();
        assert!((s - 2.4_f64.sqrt()).abs() < 1e-12, "{s}");
        // Mean x not zero: (3, 5), (5, 9) is y = 2x - 1.
        let (a, b) = line(&[(3.0, 5.0), (5.0, 9.0)]).unwrap();
        assert!((a - 2.0).abs() < 1e-12 && (b + 1.0).abs() < 1e-12);
    }

    #[test]
    fn fuel_is_taken_back_to_the_last_clean_lap() {
        // 60 s laps, 2 L each: 1.5 kg a lap at 0.022 s a kg.
        let mut rows: Vec<SheetRow> = (1..=5)
            .map(|l| row(l, 60.0 + 0.1 * f64::from(l), Some(2.0)))
            .collect();
        rows[3].clean = false;
        let p = pace(&rows).unwrap();
        assert_eq!(
            p.laps.iter().map(|l| l.lap).collect::<Vec<_>>(),
            vec![2, 3, 5]
        );
        let mean = (60.2 + 60.3 + 60.5) / 3.0;
        assert!((p.sec_per_kg - 0.022 * mean / 60.0).abs() < 1e-12);
        // Lap 2 carries laps 2, 3 and 4 of fuel over lap 5: 4.5 kg.
        assert_eq!(p.laps[0].fuel_kg, Some(4.5));
        assert_eq!(p.laps[1].fuel_kg, Some(3.0));
        assert_eq!(p.laps[2].fuel_kg, Some(0.0));
        let c = p.laps[0].corrected_s.unwrap();
        assert!((c - (60.2 - 4.5 * p.sec_per_kg)).abs() < 1e-12);
        assert!((p.raw_slope_s - 0.1).abs() < 1e-12);
        // 1.5 kg a lap more taken off the earlier laps: the fade is steeper.
        let fade = p.fade_s.unwrap();
        assert!((fade - (0.1 + 1.5 * p.sec_per_kg)).abs() < 1e-9, "{fade}");
        assert!(p.spread_s < 1e-9);
        assert_eq!(p.sector_spread_s.len(), 2);
    }

    #[test]
    fn each_corner_has_its_spread_as_each_sector() {
        let mut rows: Vec<SheetRow> = (1..=5).map(|l| row(l, 60.0, Some(2.0))).collect();
        let second = [30.0, 30.2, 30.0, 30.4];
        for (r, b) in rows[1..].iter_mut().zip(second) {
            r.corners = vec![Some(30.0), Some(b)];
        }
        // The first lap is no pace: its corners are not read.
        rows[0].corners = vec![None];
        let p = pace(&rows).unwrap();
        let points = |v: [f64; 4]| -> Vec<(f64, f64)> { (2..).map(f64::from).zip(v).collect() };
        assert_eq!(
            p.corner_spread_s,
            vec![off_line(&points([30.0; 4])), off_line(&points(second))]
        );
        assert!(p.corner_spread_s[1].unwrap() > 0.1);
        // A counted lap without a time there: no spread for that corner.
        rows[3].corners[1] = None;
        assert_eq!(pace(&rows).unwrap().corner_spread_s[1], None);
        // Without corners, none.
        assert!(pace(&rows[..1]).is_none());
        let plain: Vec<SheetRow> = (1..=5).map(|l| row(l, 60.0, Some(2.0))).collect();
        assert!(pace(&plain).unwrap().corner_spread_s.is_empty());
        // Read from five counted laps on.
        let mut more = rows.clone();
        more[3].corners[1] = Some(30.4);
        assert_eq!(corner_spread(&more[..5]), vec![None; 0], "four counted");
        more.push(row(6, 60.0, Some(2.0)));
        more[5].corners = vec![Some(30.0), Some(30.0)];
        assert_eq!(corner_spread(&more), pace(&more).unwrap().corner_spread_s);
        assert_eq!(corner_spread(&more).len(), 2);
    }

    #[test]
    fn a_stop_ends_a_stint() {
        let pitted = |n: i32, pit: i32| {
            let mut rows: Vec<SheetRow> = (1..=n).map(|l| row(l, 60.0, Some(2.0))).collect();
            let p = &mut rows[(pit - 1) as usize];
            p.pit = true;
            p.clean = false;
            rows
        };
        let laps = |p: Pace| p.laps.iter().map(|l| l.lap).collect::<Vec<_>>();
        // In at 4: the stint after it, its fuel only.
        let p = pace(&pitted(8, 4)).unwrap();
        assert_eq!(laps(p.clone()), [5, 6, 7, 8]);
        assert_eq!(p.laps[0].fuel_kg, Some(4.5));
        // In at 5: two laps after are too few, the stint before it is read.
        assert_eq!(laps(pace(&pitted(7, 5)).unwrap()), [2, 3, 4]);
        assert_eq!(
            stints(&pitted(7, 5))
                .iter()
                .map(|s| s.len())
                .collect::<Vec<_>>(),
            [5, 2]
        );
        // A stop on two laps, in and out: one cut, after the in-lap.
        let mut two = pitted(8, 4);
        two[4].pit = true;
        assert_eq!(
            stints(&two).iter().map(|s| s.len()).collect::<Vec<_>>(),
            [4, 4]
        );
        // Out of the pits at the start, and a stop at the last lap.
        let mut ends = pitted(4, 4);
        ends[0].pit = true;
        assert_eq!(
            stints(&ends).iter().map(|s| s.len()).collect::<Vec<_>>(),
            [4]
        );
        assert!(stints(&[]).is_empty());
    }

    #[test]
    fn every_stint_is_put_back_to_its_own_fuel() {
        let mut rows: Vec<SheetRow> = (1..=12).map(|l| row(l, 60.0, Some(2.0))).collect();
        rows[5].pit = true;
        rows[5].clean = false;
        let c = corrected(&rows);
        assert_eq!(c.len(), 2);
        let laps = |k: usize| c[k].iter().map(|p| p.0).collect::<Vec<_>>();
        // The first lap is not pace, nor the stop's.
        assert_eq!(laps(0), [2, 3, 4, 5]);
        assert_eq!(laps(1), [7, 8, 9, 10, 11, 12]);
        // Each at the fuel of its own last lap: the last as it was.
        assert_eq!(c[0].last(), Some(&(5, 60.0)));
        assert_eq!(c[1].last(), Some(&(12, 60.0)));
        // Heavier before: as fast at the last lap's fuel would be quicker.
        assert_eq!(c[0][0], (2, 59.901));
        assert_eq!(c[1][0], (7, 59.835));
        // A stint under the laps it takes is left empty.
        assert_eq!(corrected(&rows[..3]), vec![Vec::<(i32, f64)>::new()]);
    }

    #[test]
    fn each_stint_in_figures() {
        // Laps 1-4 then in at 4; 5-9 after, lap 7 under a flag.
        let mut rows: Vec<SheetRow> = (1..=9)
            .map(|l| row(l, 60.0 + 0.1 * f64::from(l), Some(2.0)))
            .collect();
        rows[3].pit = true;
        rows[3].clean = false;
        rows[6].clean = false;
        rows[4].fuel_l = None;
        let s = stint_figures(&rows);
        assert_eq!(s.len(), 2);
        // Lap 1 is the first, lap 4 the stop: laps 2 and 3, too few for a fade.
        assert_eq!((s[0].first_lap, s[0].last_lap, s[0].counted), (1, 4, 2));
        assert_eq!(s[0].best_s, Some(60.2));
        assert!((s[0].median_s.unwrap() - 60.25).abs() < 1e-12);
        assert_eq!(s[0].fade_s, None);
        assert_eq!(s[0].fuel_l, Some(8.0));
        // Laps 5, 6, 8, 9: an odd count's middle is one lap, an even's two.
        assert_eq!((s[1].first_lap, s[1].last_lap, s[1].counted), (5, 9, 4));
        assert_eq!(s[1].best_s, Some(60.5));
        assert!((s[1].median_s.unwrap() - 60.7).abs() < 1e-12);
        assert_eq!(s[1].fade_s, None, "lap 5 has no fuel figure");
        assert_eq!(s[1].fuel_l, Some(8.0));
        rows[4].fuel_l = Some(2.0);
        rows[5].clean = false;
        let s = stint_figures(&rows);
        assert!((s[1].median_s.unwrap() - 60.8).abs() < 1e-12);
        let fade = stint_pace(&rows[4..]).unwrap().fade_s;
        assert!(fade.unwrap() > 0.1);
        assert_eq!(s[1].fade_s, fade);
        assert_eq!(s[1].fuel_l, Some(10.0));
        let none: Vec<SheetRow> = (1..=2).map(|l| row(l, 60.0, None)).collect();
        let s = stint_figures(&none);
        assert_eq!(
            (s[0].counted, s[0].median_s, s[0].fuel_l),
            (1, Some(60.0), None)
        );
        // A stint of its first lap alone counts none: no best, no middle.
        let s = stint_figures(&none[..1]);
        assert_eq!((s[0].counted, s[0].best_s, s[0].median_s), (0, None, None));
        assert_eq!(s[0].fuel_per_lap_l, None);
    }

    #[test]
    fn a_stint_takes_its_counted_laps_fuel_on_average() {
        // Laps 2 and 3 count: 2.0 and 3.0 L. The first and the stop's lap
        // (5.0 L each) do not.
        let mut rows: Vec<SheetRow> = (1..=4).map(|l| row(l, 60.0, Some(5.0))).collect();
        rows[1].fuel_l = Some(2.0);
        rows[2].fuel_l = Some(3.0);
        rows[3].pit = true;
        rows[3].clean = false;
        assert_eq!(stint_figures(&rows)[0].fuel_per_lap_l, Some(2.5));
        rows[2].fuel_l = None;
        assert_eq!(stint_figures(&rows)[0].fuel_per_lap_l, Some(2.0));
    }

    #[test]
    fn a_stop_costs_its_in_and_out_lap_over_two_at_the_stints_pace() {
        // Laps 2-4 at 60.0, 60.5 and 61.0 (middle 60.5); in at 5 (80.0),
        // out at 6 (75.0).
        let times = [60.0, 60.0, 60.5, 61.0, 80.0, 75.0, 60.0];
        let mut rows: Vec<SheetRow> = (1..=7)
            .map(|l| row(l, times[(l - 1) as usize], Some(2.0)))
            .collect();
        rows[4].pit = true;
        rows[4].clean = false;
        rows[5].clean = false;
        let mut stop = crate::race::Stop {
            in_lap: 5,
            out_lap: Some(6),
            lane_s: None,
            still_s: None,
            fuel_l: None,
            lost_s: None,
        };
        assert_eq!(stop_lost_s(&rows, &stop), Some(80.0 + 75.0 - 121.0));
        // No lap counted before it: the pace of the stint after (lap 7,
        // 60.0 s).
        let mut first = rows.clone();
        for r in &mut first[..4] {
            r.clean = false;
        }
        assert_eq!(stop_lost_s(&first, &stop), Some(80.0 + 75.0 - 120.0));
        first[6].clean = false;
        assert_eq!(stop_lost_s(&first, &stop), None);
        // No out-lap yet, or no time on it: not known.
        rows[5].time_s = None;
        assert_eq!(stop_lost_s(&rows, &stop), None);
        stop.out_lap = None;
        assert_eq!(stop_lost_s(&rows, &stop), None);
        // A lap that ends no stint: none.
        stop.in_lap = 3;
        stop.out_lap = Some(4);
        assert_eq!(stop_lost_s(&rows, &stop), None);
    }

    #[test]
    fn no_fuel_figure_no_correction() {
        let mut rows: Vec<SheetRow> = (1..=4).map(|l| row(l, 60.0, Some(2.0))).collect();
        rows[2].fuel_l = None;
        let p = pace(&rows).unwrap();
        assert_eq!(p.laps[0].fuel_kg, None);
        assert_eq!(p.laps[2].fuel_kg, Some(0.0));
        assert_eq!(p.fade_s, None);
        assert!(notes(&p).is_empty());
        // Four clean laps after the first are enough.
        let five: Vec<SheetRow> = (1..=5).map(|l| row(l, 60.0, Some(2.0))).collect();
        assert_eq!(pace(&five).unwrap().laps.len(), 4);
        // Two clean laps after the first are too few.
        rows[3].clean = false;
        assert_eq!(pace(&rows), None);
    }

    #[test]
    fn notes_at_their_edges() {
        let mut p = Pace {
            laps: vec![],
            raw_slope_s: 0.02,
            fade_s: Some(FADE_S),
            spread_s: SPREAD_S,
            sector_spread_s: vec![Some(0.1), None, Some(0.25)],
            corner_spread_s: Vec::new(),
            sec_per_kg: 0.03,
        };
        assert_eq!(loosest(&p), Some((2, 0.25)));
        assert_eq!(
            notes(&p),
            vec![
                "タイヤのたれ 1 周 +0.05 秒（燃料補正後。見かけは +0.02 秒）。考えられる原因は空気圧・キャンバー・立ち上がりの空転",
                "周ごとのばらつき 0.30 秒。一番ばらつくのは S3（0.25 秒）。その区間のブレーキと立ち上がりを周ごとに重ねる",
            ]
        );
        // A hidden 0.006 s shows as 0.01, 0.004 s as nothing.
        p.raw_slope_s = FADE_S - 0.006;
        assert!(notes(&p)[0].contains("（燃料補正後。見かけは +0.04 秒）"));
        p.raw_slope_s = FADE_S - 0.004;
        assert!(notes(&p)[0].starts_with("タイヤのたれ 1 周 +0.05 秒（燃料補正後）。"));
        p.fade_s = Some(-FADE_S);
        p.spread_s = SPREAD_S - 0.001;
        assert_eq!(
            notes(&p),
            vec![
                "燃料補正後も 1 周 0.05 秒ずつ速くなる。路面かタイヤが良くなったか、ドライバーが慣れた"
            ]
        );
        p.fade_s = Some(FADE_S - 0.001);
        assert!(notes(&p).is_empty());
        p.fade_s = Some(-FADE_S + 0.001);
        assert!(notes(&p).is_empty());
    }
}
