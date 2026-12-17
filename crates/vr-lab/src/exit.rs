//! How each lap leaves each corner: where the throttle goes back on, how
//! long it takes to full, whether it is lifted on the way or the rear
//! wheels spin, and what the speed out of the corner is worth down the
//! straight after it, against a reference lap.
//!
//! An exit runs from where a stop of [`crate::brake`] ends (the slowest
//! point, or the pedal off where that is later) to where the next stop's
//! first part begins (up to [`crate::brake::LEAD_M`] before its brake
//! point), so the brake parts and the exit parts never share metres: the
//! straight's last metres are the next stop's. Its parts are cut
//! where the reference's throttle changes: back on, full. The time each lap
//! loses in a part is read off the distance grid, as for the brakes.

use serde::Serialize;

use crate::brake::{Advice, MIN_LOSS_S, SAME_PEDAL, Zone, reapplies};
use crate::compare::{Aligned, Overlay};
use crate::stats::{FULL_THROTTLE_PCT, PEDAL_ON_PCT};

/// The parts of an exit.
pub const PHASES: [&str; 3] = ["踏み始めまで", "全開まで", "直線"];

/// How far before an exit starts a lap may have its throttle back on, and
/// still be the same exit.
pub const EARLY_M: f64 = 80.0;
/// The slower rear wheel this much faster than the car, and at least
/// [`SPIN_KMH`] faster, spins: the slower one, as the outside rear runs
/// faster in a tight turn without spinning.
pub const SPIN_SLIP: f64 = 0.05;
pub const SPIN_KMH: f64 = 2.0;
/// Under this speed the wheel speeds say too little.
pub const SPIN_FROM_KMH: f64 = 30.0;
/// Lifts count once the throttle is this far on: less is balancing the
/// car in the turn.
pub const LIFT_FROM_PCT: f64 = 50.0;
/// The throttle let go by this much below the highest it was, before it
/// is back on: a press that came to nothing, the driver feeling for grip.
pub const HUNT_PCT: f64 = 3.0;
/// Metres past the reference's full throttle where the exit speed is read.
pub const EXIT_M: f64 = 50.0;
/// Differences under these are the same: metres, seconds, km/h.
pub const SAME_M: f64 = 3.0;
pub const SAME_S: f64 = 0.05;
pub const SAME_KMH: f64 = 1.0;
/// ... or this share of the speed, where more.
pub const SAME_SHARE: f64 = 0.01;

/// One part of an exit, from and to metres.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Phase {
    pub name: &'static str,
    pub from_m: f64,
    pub to_m: f64,
}

/// Seconds the throttle must stay on for the driver to be back on it.
pub const PICKUP_HOLD_S: f64 = 0.2;

/// The throttle of one lap out of one corner.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Shape {
    /// Where the throttle rises [`PEDAL_ON_PCT`] over its lowest after the
    /// brakes: back on.
    pub pickup_m: f64,
    /// The lowest throttle before that: over [`PEDAL_ON_PCT`] the driver
    /// never lifted.
    pub low_pct: f64,
    /// Where the longest stretch at [`FULL_THROTTLE_PCT`] starts; none
    /// where it never gets there before the next brake point.
    pub full_m: Option<f64>,
    /// Seconds from back on to full.
    pub to_full_s: Option<f64>,
    /// Lifts on the way to full and back on, once past [`LIFT_FROM_PCT`].
    pub lifts: usize,
    /// Small presses let go before back on ([`HUNT_PCT`]), off the
    /// brakes: feeling for the throttle at the apex.
    pub hunts: usize,
    /// Metres with the rears spinning ([`SPIN_SLIP`]) on the throttle, from
    /// the reference's back on to [`EXIT_M`] past its full, the same
    /// metres for every lap. None where the rear wheel speeds are not
    /// recorded.
    pub spin_m: Option<f64>,
    pub min_kmh: Option<f64>,
    /// Speed [`EXIT_M`] past the reference's full throttle.
    pub exit_kmh: Option<f64>,
    /// Speed at the next brake point.
    pub end_kmh: Option<f64>,
}

/// One lap out of one corner.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LapExit {
    pub lap: i32,
    /// Seconds lost in each of [`PHASES`] against the reference: + slower.
    pub losses: Vec<f64>,
    pub total_s: f64,
    pub shape: Option<Shape>,
}

/// The exit of a corner: its parts and each lap.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Exit {
    /// The corner of the stop before it.
    pub corner: String,
    pub from_m: f64,
    pub to_m: f64,
    pub phases: Vec<Phase>,
    /// The reference first.
    pub laps: Vec<LapExit>,
}

/// The exit after each stop of `zones` (made from `o` with the same
/// reference), to the next stop's brake point or the end of the lap.
pub fn exits(o: &Overlay, zones: &[Zone], reference: usize) -> Vec<Exit> {
    let (Some(r), Some(last)) = (o.laps.get(reference), o.grid.len().checked_sub(1)) else {
        return Vec::new();
    };
    let step = crate::compare::step(&o.grid);
    let row = |m: f64| crate::compare::row_at(&o.grid, m);
    zones
        .iter()
        .enumerate()
        .filter_map(|(k, z)| {
            let start = row(z.to_m);
            let end = zones
                .get(k + 1)
                .and_then(|n| n.phases.first())
                .map_or(last, |p| row(p.from_m))
                .max(start);
            let early = (EARLY_M / step).round() as usize;
            let first = shape(&o.grid, r, (start, end), early, None, None)?;
            // The spin is counted over the reference's metres for all.
            let window = (
                row(first.pickup_m),
                first.full_m.map_or(end, |m| row(m + EXIT_M).min(end)),
            );
            let at = |m: Option<f64>| m.map_or(end, row).clamp(start, end);
            let pickup = at(Some(first.pickup_m));
            let full = at(first.full_m).max(pickup);
            let cuts = [start, pickup, full, end];
            let phases = PHASES
                .iter()
                .zip(cuts.windows(2))
                .map(|(name, c)| Phase {
                    name,
                    from_m: o.grid[c[0]],
                    to_m: o.grid[c[1]],
                })
                .collect();
            let exit_row = first.full_m.map(|m| row(m + EXIT_M).min(end));
            let laps = o
                .laps
                .iter()
                .map(|l| {
                    let losses: Vec<f64> = cuts
                        .windows(2)
                        .map(|c| (l.time[c[1]] - l.time[c[0]]) - (r.time[c[1]] - r.time[c[0]]))
                        .collect();
                    LapExit {
                        lap: l.lap,
                        total_s: losses.iter().sum(),
                        losses,
                        shape: shape(&o.grid, l, (start, end), early, exit_row, Some(window)),
                    }
                })
                .collect();
            Some(Exit {
                corner: z.corner.clone(),
                from_m: o.grid[start],
                to_m: o.grid[end],
                phases,
                laps,
            })
        })
        .collect()
}

/// Each row of lap `l`: whether the rears spin on the throttle, the
/// slower one [`SPIN_SLIP`] and [`SPIN_KMH`] faster than the car, from
/// [`SPIN_FROM_KMH`]. None where the rear wheel speeds or the throttle are
/// not recorded; no row spins without the car's speed.
pub fn spinning(l: &Aligned) -> Option<Vec<bool>> {
    let throttle = l.channels.get("throttle_pct")?;
    let rears: Vec<&Vec<f64>> = ["lr", "rr"]
        .iter()
        .filter_map(|w| l.channels.get(&format!("{w}_speed_kmh")))
        .collect();
    if rears.is_empty() {
        return None;
    }
    let speed = l.channels.get("speed_kmh");
    Some(
        (0..throttle.len())
            .map(|i| {
                speed.is_some_and(|v| {
                    let slower = rears.iter().map(|w| w[i]).fold(f64::INFINITY, f64::min);
                    throttle[i] >= PEDAL_ON_PCT
                        && v[i] >= SPIN_FROM_KMH
                        && slower.is_finite()
                        && slower - v[i] >= (v[i] * SPIN_SLIP).max(SPIN_KMH)
                })
            })
            .collect(),
    )
}

/// The throttle of lap `l` between rows `start` and `end` of `grid`: back
/// on up to `early` rows before `start`, once off the brakes. The exit
/// speed is read at row `exit`, the spin counted over `spin`, where given.
fn shape(
    grid: &[f64],
    l: &Aligned,
    (start, end): (usize, usize),
    early: usize,
    exit: Option<usize>,
    spin: Option<(usize, usize)>,
) -> Option<Shape> {
    let throttle = l.channels.get("throttle_pct")?;
    let speed = l.channels.get("speed_kmh");
    let from = start.saturating_sub(early);
    // Not before the brakes are off.
    let from = l.channels.get("brake_pct").map_or(from, |b| {
        (from..=start)
            .rev()
            .find(|&i| b[i] >= PEDAL_ON_PCT)
            .map_or(from, |i| (i + 1).min(start))
    });
    // Full: the start of the longest stretch at full, the straight.
    let mut full: Option<(usize, usize)> = None;
    let mut run: Option<usize> = None;
    for (i, &t) in throttle.iter().enumerate().take(end + 1).skip(from) {
        if t >= FULL_THROTTLE_PCT {
            let a = *run.get_or_insert(i);
            if full.is_none_or(|(fa, fb)| i - a > fb - fa) {
                full = Some((a, i));
            }
        } else {
            run = None;
        }
    }
    let full = full.map(|(a, _)| a);
    let until = full.unwrap_or(end);
    // Back on: the first rise off the lowest throttle after the brakes.
    // Rows with no throttle read cannot be the lowest.
    let low = (from..=until)
        .filter(|&i| throttle[i].is_finite())
        .reduce(|m, i| if throttle[i] < throttle[m] { i } else { m })
        .unwrap_or(from);
    // Kept over half of that for PICKUP_HOLD_S: a blip of the pedal
    // mid-corner, back to nothing, is not the throttle back on.
    let on = |i: usize| throttle[i] >= throttle[low] + PEDAL_ON_PCT;
    let kept = |j: usize| throttle[j] > throttle[low] + PEDAL_ON_PCT / 2.0;
    let time = |i: usize| l.time[i];
    let pickup = (low..=until)
        .find(|&i| {
            on(i)
                && (i..=until)
                    .take_while(|&j| time(j) - time(i) < PICKUP_HOLD_S)
                    .all(kept)
        })
        .unwrap_or(low);
    let step = crate::compare::step(grid);
    let spinning = spinning(l);
    let spin_m = spin.zip(spinning).map(|((spin_from, spin_to), rows)| {
        (spin_from..=spin_to.max(spin_from))
            .filter(|&i| rows.get(i).copied().unwrap_or(false))
            .count() as f64
            * step
    });
    // Lifts once well on: less is balancing the car in the turn.
    let lifts = (pickup..=until)
        .find(|&i| throttle[i] >= LIFT_FROM_PCT)
        .map_or(0, |a| reapplies(&throttle[a..=until]));
    let hunts = releases(&throttle[from.min(pickup)..pickup], HUNT_PCT);
    Some(Shape {
        pickup_m: grid[pickup],
        low_pct: throttle[low],
        full_m: full.map(|f| grid[f]),
        to_full_s: full.map(|f| time(f) - time(pickup)),
        lifts,
        hunts,
        spin_m,
        min_kmh: speed.and_then(|v| {
            v[from..=until]
                .iter()
                .copied()
                .filter(|x| x.is_finite())
                .min_by(f64::total_cmp)
        }),
        exit_kmh: speed.zip(exit).map(|(v, i)| v[i]),
        end_kmh: speed.map(|v| v[end]),
    })
}

/// Times `v` fell `pct` below the highest it reached since it last rose
/// that much off its lowest: each press let go.
pub fn releases(v: &[f64], pct: f64) -> usize {
    let mut count = 0;
    let mut high = f64::NEG_INFINITY;
    let mut low = f64::INFINITY;
    let mut fell = false;
    for &x in v.iter().filter(|x| x.is_finite()) {
        if fell {
            low = low.min(x);
            if x >= low + pct {
                fell = false;
                high = x;
            }
        } else {
            high = high.max(x);
            if x <= high - pct {
                count += 1;
                fell = true;
                low = x;
            }
        }
    }
    count
}

/// What a lap's throttle did against the reference's, each difference
/// past the thresholds in words, as a target: the part it belongs to, and
/// what to do.
fn differences(r: &Shape, s: &Shape) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    let same = |b: f64| (b * SAME_SHARE).max(SAME_KMH);
    let slower = |a: Option<f64>, b: Option<f64>| match (a, b) {
        (Some(a), Some(b)) if a <= b - same(b) => Some((a, b)),
        _ => None,
    };
    let late = s.pickup_m - r.pickup_m;
    if late >= SAME_M {
        out.push((
            PHASES[0],
            format!(
                "踏み始めが {late:.0} m 遅い。基準の {:.0} m で踏み始める",
                r.pickup_m
            ),
        ));
    }
    if let Some((a, b)) = slower(s.min_kmh, r.min_kmh) {
        out.push((
            PHASES[0],
            format!("最低速度 {a:.0} km/h（基準 {b:.0} km/h）。旋回で速度を残す"),
        ));
    }
    if s.hunts > r.hunts {
        out.push((
            PHASES[0],
            format!(
                "踏み始める前に {} 回アクセルを探っている（基準 {} 回）。踏むと決めたら一度で",
                s.hunts, r.hunts
            ),
        ));
    }
    if s.lifts > r.lifts {
        out.push((
            PHASES[1],
            format!(
                "全開までに {} 回戻している（基準 {} 回）。一度で全開まで踏む",
                s.lifts, r.lifts
            ),
        ));
    }
    let (spin, of) = (s.spin_m.unwrap_or(0.0), r.spin_m.unwrap_or(0.0));
    if spin - of >= SAME_M {
        out.push((
            PHASES[1],
            format!("後輪が {spin:.0} m 空転（基準 {of:.0} m）。踏み込みをゆるやかに"),
        ));
    }
    match (s.to_full_s, r.to_full_s) {
        (Some(a), Some(b)) if a - b >= SAME_S => out.push((
            PHASES[1],
            format!("全開まで {a:.2} s（基準 {b:.2} s）。{b:.2} s で全開に"),
        )),
        (None, Some(_)) => out.push((
            PHASES[1],
            "全開にしていない。直線の前に全開まで踏む".to_string(),
        )),
        _ => {}
    }
    if let (Some(a), Some(b)) = (s.full_m, r.full_m)
        && a - b >= SAME_M
    {
        out.push((
            PHASES[1],
            format!("全開が {:.0} m 遅い。基準の {b:.0} m で全開に", a - b),
        ));
    }
    if let Some((a, b)) = slower(s.exit_kmh, r.exit_kmh) {
        let carried = slower(s.end_kmh, r.end_kmh).map_or(String::new(), |(c, d)| {
            format!("。次のブレーキでも {:.0} km/h 低い", d - c)
        });
        out.push((
            PHASES[2],
            format!("立ち上がりの速度 {a:.0} km/h（基準 {b:.0} km/h）{carried}"),
        ));
    }
    out
}

/// The part of an exit lap `lap` loses most in against the reference, and
/// what to do with the throttle, as a target: what differs in that part
/// first, else what differs anywhere, else that the throttle is the
/// reference's. None where it loses under [`MIN_LOSS_S`] in every part,
/// or has no throttle.
pub fn advice(e: &Exit, lap: usize) -> Option<Advice> {
    let l = e.laps.get(lap)?;
    let (r, s) = (e.laps.first()?.shape.as_ref()?, l.shape.as_ref()?);
    let (i, loss) = l
        .losses
        .iter()
        .copied()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    if loss < MIN_LOSS_S {
        return None;
    }
    let all = differences(r, s);
    let said = all
        .iter()
        .find(|(p, _)| *p == PHASES[i])
        .or(all.first())
        .map_or_else(|| SAME_PEDAL.to_string(), |(_, said)| said.clone());
    Some(Advice {
        phase: PHASES[i],
        loss_s: loss,
        said,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::brake::{LapBrake, Phase as BrakePhase};

    fn aligned(lap: i32, f: impl Fn(usize) -> [(&'static str, f64); 4], extra: &[f64]) -> Aligned {
        let mut channels: BTreeMap<String, Vec<f64>> = BTreeMap::new();
        for i in 0..300 {
            for (k, v) in f(i) {
                channels.entry(k.to_string()).or_default().push(v);
            }
        }
        Aligned {
            session: "s".into(),
            lap,
            time_s: None,
            time: (0..300).map(|i| i as f64 * 0.04 + extra[i]).collect(),
            channels,
        }
    }

    fn speed(i: usize) -> f64 {
        if i == 110 {
            60.0
        } else {
            90.0 + i as f64 / 10.0
        }
    }

    fn zone(to_m: f64, onset_m: f64) -> Zone {
        Zone {
            corner: "T1".into(),
            from_m: 0.0,
            to_m,
            apex_m: to_m,
            min_kmh: None,
            // The part before the brakes starts 40 m before them.
            phases: vec![
                BrakePhase {
                    name: "ブレーキ前",
                    from_m: (onset_m - 40.0).max(0.0),
                    to_m: onset_m,
                },
                BrakePhase {
                    name: "踏み込み",
                    from_m: onset_m,
                    to_m: onset_m,
                },
            ],
            laps: Vec::<LapBrake>::new(),
        }
    }

    fn overlay() -> Overlay {
        let reference = aligned(
            1,
            |i| {
                let t = if i < 120 {
                    0.0
                } else {
                    (10.0 * (i - 119) as f64).min(100.0)
                };
                [
                    ("throttle_pct", t),
                    ("speed_kmh", speed(i)),
                    ("lr_speed_kmh", speed(i)),
                    ("rr_speed_kmh", speed(i)),
                ]
            },
            &[0.0; 300],
        );
        // Back on at 125, lifted at 131, full at 135; the rear spins from
        // 125 to 135. A hundredth of a second slower a row from 121 to 130.
        let extra: Vec<f64> = (0..300)
            .map(|i| 0.01 * (i.clamp(120, 130) - 120) as f64)
            .collect();
        let other = aligned(
            2,
            |i| {
                let t = match i {
                    // Feeling for it under the on threshold: 6 presses.
                    112..=123 if i % 2 == 0 => 4.0,
                    0..125 => 0.0,
                    125..=130 => 10.0 * (i - 124) as f64,
                    131 => 40.0,
                    132..=135 => 40.0 + 15.0 * (i - 131) as f64,
                    _ => 100.0,
                };
                let rear = if (125..=135).contains(&i) {
                    speed(i) * 1.06
                } else {
                    speed(i)
                };
                [
                    ("throttle_pct", t),
                    ("speed_kmh", speed(i) - 1.0),
                    ("lr_speed_kmh", rear),
                    ("rr_speed_kmh", rear),
                ]
            },
            &extra,
        );
        Overlay {
            grid: (0..300).map(|i| i as f64).collect(),
            laps: vec![reference, other],
        }
    }

    #[test]
    fn an_exit_is_cut_where_the_reference_throttle_changes() {
        let o = overlay();
        let e = exits(&o, &[zone(110.0, 0.0), zone(290.0, 250.0)], 0);
        assert_eq!(e.len(), 2);
        let x = &e[0];
        // To where the next stop's first part begins, 40 m before its
        // brake point at 250.
        assert_eq!((x.corner.as_str(), x.from_m, x.to_m), ("T1", 110.0, 210.0));
        let cuts: Vec<(f64, f64)> = x.phases.iter().map(|p| (p.from_m, p.to_m)).collect();
        assert_eq!(cuts, [(110.0, 120.0), (120.0, 129.0), (129.0, 210.0)]);
        assert_eq!(x.laps[0].losses, [0.0; 3]);
        let l = &x.laps[1];
        assert_eq!(l.lap, 2);
        assert!((l.losses[0]).abs() < 1e-12);
        assert!((l.losses[1] - 0.09).abs() < 1e-12, "{:?}", l.losses);
        assert!((l.losses[2] - 0.01).abs() < 1e-12);
        assert!((l.total_s - 0.10).abs() < 1e-12);
        let r = x.laps[0].shape.as_ref().unwrap();
        assert_eq!((r.pickup_m, r.full_m), (120.0, Some(129.0)));
        assert!((r.to_full_s.unwrap() - 0.36).abs() < 1e-12);
        assert_eq!((r.lifts, r.spin_m), (0, Some(0.0)));
        assert_eq!(r.min_kmh, Some(60.0));
        assert_eq!(r.exit_kmh, Some(speed(179)));
        assert_eq!(r.end_kmh, Some(speed(210)));
        let s = l.shape.as_ref().unwrap();
        assert_eq!((s.pickup_m, s.full_m, s.lifts), (125.0, Some(135.0), 1));
        assert_eq!((r.hunts, s.hunts), (0, 6));
        assert_eq!(s.spin_m, Some(11.0), "125 to 135");
        assert_eq!(
            s.exit_kmh,
            Some(speed(179) - 1.0),
            "where the reference's is read"
        );
        // The last exit runs to the end of the lap; it never gets full
        // before then in neither lap here, so none.
        let last = &e[1];
        assert_eq!((last.from_m, last.to_m), (290.0, 299.0));
        // Without the throttle there is nothing to cut by.
        let mut bare = overlay();
        bare.laps[0].channels.remove("throttle_pct");
        assert!(exits(&bare, &[zone(110.0, 0.0)], 0).is_empty());
        assert!(exits(&o, &[zone(110.0, 0.0)], 2).is_empty());
        // Without the rears no spin is known.
        let mut dry = overlay();
        for l in &mut dry.laps {
            l.channels.remove("lr_speed_kmh");
            l.channels.remove("rr_speed_kmh");
        }
        let d = exits(&dry, &[zone(110.0, 0.0)], 0);
        assert_eq!(d[0].laps[1].shape.as_ref().unwrap().spin_m, None);
        assert_eq!(
            advice(&e[0], 1).map(|a| (a.phase, a.said)),
            Some((
                "全開まで",
                "全開までに 1 回戻している（基準 0 回）。一度で全開まで踏む".into()
            ))
        );
    }

    #[test]
    fn a_lap_never_full_has_no_time_to_full() {
        let mut o = overlay();
        for v in o.laps[1].channels.get_mut("throttle_pct").unwrap() {
            *v = v.min(90.0);
        }
        let e = exits(&o, &[zone(110.0, 0.0), zone(290.0, 250.0)], 0);
        let s = e[0].laps[1].shape.as_ref().unwrap();
        assert_eq!((s.full_m, s.to_full_s), (None, None));
        assert_eq!(s.pickup_m, 125.0);
        assert_eq!(s.spin_m, Some(11.0), "to the end, the full not reached");
    }

    fn throttle(o: &mut Overlay) -> &mut Vec<f64> {
        o.laps[1].channels.get_mut("throttle_pct").unwrap()
    }

    #[test]
    fn back_on_is_after_the_brakes_and_full_is_the_straight() {
        let first = |o: &Overlay| {
            exits(o, &[zone(110.0, 0.0), zone(290.0, 250.0)], 0)[0].laps[1]
                .shape
                .clone()
                .unwrap()
        };
        // A blip of throttle while braking is not back on.
        let mut o = overlay();
        for v in &mut throttle(&mut o)[90..96] {
            *v = 50.0;
        }
        assert_eq!(first(&o).pickup_m, 90.0, "no brakes recorded");
        o.laps[1].channels.insert(
            "brake_pct".into(),
            (0..300)
                .map(|i| if (30..=100).contains(&i) { 20.0 } else { 0.0 })
                .collect(),
        );
        assert_eq!(first(&o).pickup_m, 125.0);
        // Never off: back on is the rise off the lowest.
        let mut o = overlay();
        for v in throttle(&mut o).iter_mut() {
            *v = v.max(30.0);
        }
        let s = first(&o);
        assert_eq!((s.low_pct, s.pickup_m), (30.0, 128.0));
        // A touch of full before a lift is not full.
        let mut o = overlay();
        throttle(&mut o)[127] = 100.0;
        assert_eq!(first(&o).full_m, Some(135.0));
        // Under the speed the wheels say little: no spin.
        let mut o = overlay();
        for v in o.laps[1].channels.get_mut("speed_kmh").unwrap() {
            *v = 29.0;
        }
        for w in ["lr_speed_kmh", "rr_speed_kmh"] {
            for v in o.laps[1].channels.get_mut(w).unwrap() {
                *v = 40.0;
            }
        }
        assert_eq!(first(&o).spin_m, Some(0.0));
    }

    #[test]
    fn a_press_let_go_counts_once_it_falls_far_enough() {
        assert_eq!(releases(&[0.0, 4.0, 0.0, 4.0, 0.0], 2.0), 2);
        assert_eq!(releases(&[0.0, 4.0, 2.0, 4.0, 2.0], 2.0), 2);
        assert_eq!(releases(&[0.0, 4.0, 2.1, 4.0, 2.1], 2.0), 0);
        assert_eq!(releases(&[0.0, 4.0, 0.0, 1.9, 0.0], 2.0), 1);
        assert_eq!(releases(&[4.0, f64::NAN, 1.0], 2.0), 1);
        assert_eq!(releases(&[], 2.0), 0);
        // The rise is measured from the trough, not from zero.
        assert_eq!(releases(&[10.0, 14.0, 11.0, 12.5, 9.0], 2.0), 1);
        assert_eq!(releases(&[10.0, 14.0, 11.0, 13.0, 10.0], 2.0), 2);
    }

    fn shaped(f: impl Fn(&mut Shape)) -> Shape {
        let mut s = Shape {
            pickup_m: 100.0,
            low_pct: 0.0,
            full_m: Some(120.0),
            to_full_s: Some(0.5),
            lifts: 0,
            hunts: 0,
            spin_m: Some(2.0),
            min_kmh: Some(80.0),
            exit_kmh: Some(150.0),
            end_kmh: Some(250.0),
        };
        f(&mut s);
        s
    }

    #[test]
    fn advice_names_the_part_lost_most_in_as_a_target() {
        let said = |part: usize, s: Shape| {
            let mut losses = vec![0.0; 3];
            losses[part] = 0.03;
            let e = Exit {
                corner: "T1".into(),
                from_m: 0.0,
                to_m: 300.0,
                phases: Vec::new(),
                laps: vec![
                    LapExit {
                        lap: 1,
                        losses: vec![0.0; 3],
                        total_s: 0.0,
                        shape: Some(shaped(|_| {})),
                    },
                    LapExit {
                        lap: 2,
                        total_s: 0.03,
                        losses,
                        shape: Some(s),
                    },
                ],
            };
            advice(&e, 1).map(|a| a.said).unwrap_or_default()
        };
        assert_eq!(
            said(0, shaped(|s| s.pickup_m = 103.0)),
            "踏み始めが 3 m 遅い。基準の 100 m で踏み始める"
        );
        assert_eq!(
            said(0, shaped(|s| s.pickup_m = 102.9)),
            SAME_PEDAL,
            "under 3 m, and the rest the same"
        );
        assert_eq!(
            said(0, shaped(|s| s.min_kmh = Some(79.0))),
            "最低速度 79 km/h（基準 80 km/h）。旋回で速度を残す"
        );
        assert_eq!(said(0, shaped(|s| s.min_kmh = Some(79.1))), SAME_PEDAL);
        assert_eq!(said(0, shaped(|s| s.min_kmh = None)), SAME_PEDAL);
        // Lost before back on, but what differs is later: said all the same.
        assert_eq!(
            said(0, shaped(|s| s.to_full_s = Some(0.55))),
            "全開まで 0.55 s（基準 0.50 s）。0.50 s で全開に"
        );
        assert_eq!(
            said(0, shaped(|s| s.hunts = 1)),
            "踏み始める前に 1 回アクセルを探っている（基準 0 回）。踏むと決めたら一度で"
        );
        assert_eq!(
            said(1, shaped(|s| s.lifts = 2)),
            "全開までに 2 回戻している（基準 0 回）。一度で全開まで踏む"
        );
        assert_eq!(
            said(1, shaped(|s| s.spin_m = Some(5.0))),
            "後輪が 5 m 空転（基準 2 m）。踏み込みをゆるやかに"
        );
        assert_eq!(said(1, shaped(|s| s.spin_m = Some(4.9))), SAME_PEDAL);
        assert_eq!(said(1, shaped(|s| s.spin_m = None)), SAME_PEDAL);
        assert_eq!(said(1, shaped(|s| s.to_full_s = Some(0.549))), SAME_PEDAL);
        assert_eq!(
            said(1, shaped(|s| s.full_m = Some(123.0))),
            "全開が 3 m 遅い。基準の 120 m で全開に"
        );
        assert_eq!(said(1, shaped(|s| s.full_m = Some(122.9))), SAME_PEDAL);
        assert_eq!(
            said(
                1,
                shaped(|s| {
                    s.full_m = None;
                    s.to_full_s = None;
                })
            ),
            "全開にしていない。直線の前に全開まで踏む"
        );
        // A hundredth of the speed, 1.5 km/h at 150; on to the next brake.
        assert_eq!(
            said(2, shaped(|s| s.exit_kmh = Some(148.5))),
            "立ち上がりの速度 148 km/h（基準 150 km/h）"
        );
        assert_eq!(said(2, shaped(|s| s.exit_kmh = Some(148.6))), SAME_PEDAL);
        assert_eq!(
            said(
                2,
                shaped(|s| {
                    s.exit_kmh = Some(147.0);
                    s.end_kmh = Some(247.5);
                })
            ),
            "立ち上がりの速度 147 km/h（基準 150 km/h）。次のブレーキでも 2 km/h 低い"
        );
        assert_eq!(
            said(
                2,
                shaped(|s| {
                    s.exit_kmh = Some(147.0);
                    s.end_kmh = Some(247.6);
                })
            ),
            "立ち上がりの速度 147 km/h（基準 150 km/h）"
        );
        // Under a hundredth everywhere: nothing to say.
        let quiet = Exit {
            corner: "T1".into(),
            from_m: 0.0,
            to_m: 1.0,
            phases: Vec::new(),
            laps: vec![
                LapExit {
                    lap: 1,
                    losses: vec![0.0; 3],
                    total_s: 0.0,
                    shape: Some(shaped(|_| {})),
                },
                LapExit {
                    lap: 2,
                    losses: vec![0.0099, 0.0, 0.0],
                    total_s: 0.0099,
                    shape: Some(shaped(|s| s.lifts = 3)),
                },
            ],
        };
        assert_eq!(advice(&quiet, 1), None);
        assert_eq!(advice(&quiet, 2), None);
    }

    #[test]
    fn metres_are_turned_into_rows_on_a_coarser_grid() {
        // The same laps on a 2 m grid: 80 m early is 40 rows, and the spin
        // is counted to 50 m past full, 25 rows.
        let mut o = overlay();
        o.grid = (0..300).map(|i| i as f64 * 2.0).collect();
        // On the throttle 50 rows before the end of the stop: too early.
        throttle(&mut o)[50..60].fill(50.0);
        // The rear spins again far down the straight.
        for w in ["lr_speed_kmh", "rr_speed_kmh"] {
            let v = o.laps[1].channels.get_mut(w).unwrap();
            for (i, x) in v.iter_mut().enumerate().take(211).skip(200) {
                *x = speed(i) * 1.06;
            }
        }
        let e = exits(&o, &[zone(220.0, 0.0), zone(580.0, 500.0)], 0);
        let s = e[0].laps[1].shape.as_ref().unwrap();
        assert_eq!(s.pickup_m, 250.0);
        assert_eq!(s.spin_m, Some(22.0), "rows 125 to 135, 2 m each");
    }

    #[test]
    fn full_is_the_first_of_the_longest_runs() {
        let full = |runs: &[(usize, usize)]| {
            let mut o = overlay();
            let t = throttle(&mut o);
            t[200..].fill(50.0);
            for &(a, b) in runs {
                t[a..=b].fill(100.0);
            }
            let e = exits(&o, &[zone(110.0, 0.0), zone(290.0, 250.0)], 0);
            e[1].laps[1].shape.as_ref().unwrap().full_m
        };
        assert_eq!(full(&[(260, 262), (270, 272)]), Some(260.0));
        assert_eq!(full(&[(260, 262), (270, 274)]), Some(270.0));
        assert_eq!(full(&[(260, 263), (270, 272)]), Some(260.0));
        assert_eq!(full(&[(299, 299)]), Some(299.0), "the last row counts");
    }

    #[test]
    fn advice_from_the_least_loss_that_counts() {
        let e = |loss: f64| Exit {
            corner: "T1".into(),
            from_m: 0.0,
            to_m: 300.0,
            phases: Vec::new(),
            laps: vec![
                LapExit {
                    lap: 1,
                    losses: vec![0.0; 3],
                    total_s: 0.0,
                    shape: Some(shaped(|_| {})),
                },
                LapExit {
                    lap: 2,
                    losses: vec![0.0, loss, 0.0],
                    total_s: loss,
                    shape: Some(shaped(|_| {})),
                },
            ],
        };
        let at = |loss| advice(&e(loss), 1).map(|a| (a.phase, a.loss_s, a.said));
        assert_eq!(
            at(MIN_LOSS_S),
            Some(("全開まで", MIN_LOSS_S, SAME_PEDAL.to_string()))
        );
        assert_eq!(at(MIN_LOSS_S - 0.001), None);
    }

    #[test]
    fn a_blip_mid_corner_is_not_the_throttle_back_on() {
        let mut o = overlay();
        let t = throttle(&mut o);
        // Rows are 0.04 s: blips of one row back to nothing, then a rise
        // that holds from row 125.
        t[100..=124].fill(0.0);
        for i in (102..=106).step_by(2) {
            t[i] = 8.0;
        }
        // On for 0.16 s, the hold's last row at exactly half: a blip as
        // well.
        t[110..=113].fill(8.0);
        t[114] = PEDAL_ON_PCT / 2.0;
        // Over half the threshold all through a hold, but never on.
        t[115..=120].fill(2.6);
        let e = exits(&o, &[zone(110.0, 0.0), zone(290.0, 250.0)], 0);
        let s = e[0].laps[1].shape.as_ref().unwrap();
        assert_eq!((s.low_pct, s.pickup_m), (0.0, 125.0));
    }

    #[test]
    fn the_hold_ends_just_short_of_its_length() {
        let mut o = overlay();
        // On for five rows, off on the sixth, exactly the hold after the
        // first: five rows held are enough.
        o.laps[1].time = (0..300).map(|k| (k as f64 - 125.0) * 0.04).collect();
        o.laps[1].time[130] = PICKUP_HOLD_S;
        let t = throttle(&mut o);
        t[100..=124].fill(0.0);
        t[125..=129].fill(8.0);
        t[130] = 0.0;
        let e = exits(&o, &[zone(110.0, 0.0), zone(290.0, 250.0)], 0);
        let s = e[0].laps[1].shape.as_ref().unwrap();
        assert_eq!((s.low_pct, s.pickup_m), (0.0, 125.0));
    }

    #[test]
    fn back_on_counts_from_the_row_after_the_brakes() {
        let mut o = overlay();
        o.laps[1].channels.insert(
            "brake_pct".into(),
            (0..300)
                .map(|i| if (30..=100).contains(&i) { 20.0 } else { 0.0 })
                .collect(),
        );
        // A breath of throttle off the brakes, then more, then back on.
        let t = throttle(&mut o);
        t[101..=104].fill(2.0);
        t[105..=124].fill(6.0);
        // A dip under half throttle is not a lift.
        t[127] = 5.0;
        let e = exits(&o, &[zone(110.0, 0.0), zone(290.0, 250.0)], 0);
        let s = e[0].laps[1].shape.as_ref().unwrap();
        assert_eq!((s.low_pct, s.pickup_m, s.lifts), (2.0, 125.0, 1));
        // The first row's throttle lost: the lowest is still read.
        throttle(&mut o)[101] = f64::NAN;
        let e = exits(&o, &[zone(110.0, 0.0), zone(290.0, 250.0)], 0);
        let s = e[0].laps[1].shape.as_ref().unwrap();
        assert_eq!((s.low_pct, s.pickup_m), (2.0, 125.0));
    }

    fn rows_of(cols: &[(&str, Vec<f64>)]) -> Aligned {
        Aligned {
            session: "s".into(),
            lap: 1,
            time_s: None,
            time: (0..cols[0].1.len()).map(|i| i as f64 * 0.1).collect(),
            channels: cols
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect(),
        }
    }

    #[test]
    fn each_row_says_whether_the_rears_spin() {
        // 100 km/h: SPIN_SLIP is 5 km/h, over SPIN_KMH. The slower rear 105
        // spins, 104.9 does not; 40 km/h needs SPIN_KMH (2), 42 spins;
        // under SPIN_FROM_KMH or off the throttle nothing does.
        let l = rows_of(&[
            (
                "speed_kmh",
                vec![100.0, 100.0, 40.0, SPIN_FROM_KMH - 0.1, 100.0, 100.0],
            ),
            (
                "throttle_pct",
                vec![100.0, 100.0, 100.0, 100.0, PEDAL_ON_PCT - 0.1, PEDAL_ON_PCT],
            ),
            ("lr_speed_kmh", vec![105.0, 104.9, 42.0, 60.0, 200.0, 120.0]),
            ("rr_speed_kmh", vec![130.0, 130.0, 41.9, 60.0, 200.0, 105.0]),
        ]);
        assert_eq!(
            spinning(&l),
            Some(vec![true, false, false, false, false, true])
        );
        let no_rears = rows_of(&[("speed_kmh", vec![100.0]), ("throttle_pct", vec![100.0])]);
        assert_eq!(spinning(&no_rears), None);
        let no_throttle = rows_of(&[("speed_kmh", vec![100.0]), ("lr_speed_kmh", vec![200.0])]);
        assert_eq!(spinning(&no_throttle), None);
        let no_speed = rows_of(&[("throttle_pct", vec![100.0]), ("lr_speed_kmh", vec![200.0])]);
        assert_eq!(spinning(&no_speed), Some(vec![false]));
    }
}
