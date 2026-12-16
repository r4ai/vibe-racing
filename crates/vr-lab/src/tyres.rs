//! Whether each tyre works in its window: the temperature across the
//! tread (outer, middle, inner) on track, the pressure, and the tread
//! worn; with the changes the spread asks for.
//!
//! The spread across the tread is what a race engineer reads first: a hot
//! middle is too much pressure, hot edges too little; an inner edge much
//! hotter than the outer is too much negative camber, about the same too
//! little. The window itself is the tyre's and not known here: the
//! defaults are a slick's, said with every number.

use serde::Serialize;

use crate::lap::{LapData, WHEELS, row_seconds};

/// Slower than this the car is in the pits or crawling: not read.
pub const MIN_KMH: f64 = 60.0;
/// The working window of a slick's surface, °C.
pub const WINDOW_C: (f64, f64) = (80.0, 100.0);
/// The middle against the mean of the edges: past this either way the
/// pressure is off. 4 °C, not 3: a lap's wobble is about 1 °C.
pub const PRESSURE_SPREAD_C: f64 = 4.0;
/// kPa of pressure for each °C of the middle against the edges: half a
/// psi for 3 °C.
pub const KPA_PER_C: f64 = 3.5 / 3.0;
/// The working window of a slick's hot pressure, kPa.
pub const TARGET_KPA: (f64, f64) = (180.0, 190.0);
/// Inner minus outer, front and rear: under the first too little negative
/// camber, over the second too much. The rears run less camber.
pub const CAMBER_SPREAD_C: [(f64, f64); 2] = [(4.0, 10.0), (0.0, 8.0)];
/// Lateral G from which a row is read: the tyre's temperature under load,
/// not cooling on the straights.
pub const CORNER_G: f64 = 0.8;
/// One end of the car hotter than the other by this works harder.
pub const AXLE_C: f64 = 8.0;
/// Laps it takes before a change read off the temperatures is more than
/// a hint: one or two laps may be a cool-down or a push.
pub const SURE_LAPS: usize = 3;

/// One tyre over a lap: time-weighted means on track.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Tyre {
    pub outer_c: f64,
    pub middle_c: f64,
    pub inner_c: f64,
    pub pressure_kpa: Option<f64>,
    /// Tread lost over the lap, points of percent.
    pub worn_pct: Option<f64>,
}

impl Tyre {
    pub fn mean_c(&self) -> f64 {
        (self.outer_c + self.middle_c + self.inner_c) / 3.0
    }

    /// The middle against the mean of the edges: above zero a hot middle.
    pub fn crown_c(&self) -> f64 {
        self.middle_c - (self.outer_c + self.inner_c) / 2.0
    }

    /// Inner minus outer.
    pub fn camber_c(&self) -> f64 {
        self.inner_c - self.outer_c
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LapTyres {
    pub lap: i32,
    /// In the order of [`WHEELS`].
    pub tyres: [Option<Tyre>; 4],
}

/// A change the tyres ask for.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Change {
    /// The wheel or the end of the car.
    pub at: &'static str,
    pub symptom: String,
    pub change: String,
}

/// The time-weighted mean of `v` over the rows of `l` on track and, where
/// the lap has lateral G, in the corners ([`CORNER_G`]).
pub fn mean(l: &LapData, v: &[f64]) -> Option<f64> {
    let speed = l.channel("speed_kmh")?;
    let lat = l.channel("lat_g");
    let (mut sum, mut s) = (0.0, 0.0);
    for i in 0..v.len() {
        let Some(dt) = row_seconds(&l.time, i) else {
            continue;
        };
        let loaded = lat.is_none_or(|g| g[i].abs() >= CORNER_G);
        if v[i].is_finite() && speed[i] >= MIN_KMH && loaded {
            sum += v[i] * dt;
            s += dt;
        }
    }
    (s > 0.0).then(|| sum / s)
}

/// Tread lost over the lap: first reading less the last.
fn worn(v: &[f64]) -> Option<f64> {
    let mut finite = v.iter().copied().filter(|x| x.is_finite());
    let first = finite.next()?;
    Some(first - finite.next_back().unwrap_or(first))
}

/// Each tyre of each lap: none without the three temperatures.
pub fn tyres(laps: &[&LapData]) -> Vec<LapTyres> {
    laps.iter()
        .map(|l| LapTyres {
            lap: l.lap,
            tyres: WHEELS.map(|(w, _)| {
                let at = |k: &str| l.channel(&format!("{w}{k}"));
                let t = |k: &str| mean(l, at(k)?);
                Some(Tyre {
                    outer_c: t("temp_o_c")?,
                    middle_c: t("temp_m_c")?,
                    inner_c: t("temp_i_c")?,
                    pressure_kpa: t("pressure_kpa").or_else(|| t("hot_kpa")),
                    worn_pct: at("tread_pct").and_then(worn),
                })
            }),
        })
        .collect()
}

/// Each tyre over all the laps: the mean of the laps that have it.
pub fn overall(laps: &[LapTyres]) -> [Option<Tyre>; 4] {
    std::array::from_fn(|k| {
        let have: Vec<Tyre> = laps.iter().filter_map(|l| l.tyres[k]).collect();
        let n = have.len() as f64;
        let avg = |f: &dyn Fn(&Tyre) -> Option<f64>| {
            let v: Vec<f64> = have.iter().filter_map(f).collect();
            (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
        };
        (n > 0.0).then(|| Tyre {
            outer_c: avg(&|t| Some(t.outer_c)).unwrap_or(f64::NAN),
            middle_c: avg(&|t| Some(t.middle_c)).unwrap_or(f64::NAN),
            inner_c: avg(&|t| Some(t.inner_c)).unwrap_or(f64::NAN),
            pressure_kpa: avg(&|t| t.pressure_kpa),
            worn_pct: avg(&|t| t.worn_pct),
        })
    })
}

/// What one tyre's spread asks for, at the end `rear` of the car: which
/// rule, the symptom and the change. Camber first: it moves the spread
/// the pressure is read from. Nothing on the pressure of a tyre out of its
/// window: a cold tyre's middle says little.
fn rules(t: &Tyre, rear: bool) -> Vec<(&'static str, String, String)> {
    let mut out = Vec::new();
    let camber = t.camber_c();
    let (lo, hi) = CAMBER_SPREAD_C[usize::from(rear)];
    if camber < lo {
        out.push((
            "camber+",
            format!("内側と外側の差 {camber:.1}°C（目安 {lo:.0}〜{hi:.0}）: 外側を使いすぎ"),
            "ネガティブキャンバーを 0.2° 増やす".to_string(),
        ));
    } else if camber > hi {
        out.push((
            "camber-",
            format!("内側と外側の差 {camber:.1}°C（目安 {lo:.0}〜{hi:.0}）: 内側だけで走っている"),
            "ネガティブキャンバーを 0.2° 減らす".to_string(),
        ));
    }
    let mean = t.mean_c();
    if window(mean) != std::cmp::Ordering::Equal {
        out.push((
            "window",
            format!(
                "平均 {mean:.0}°C で窓（{:.0}〜{:.0}°C）の{}",
                WINDOW_C.0,
                WINDOW_C.1,
                if mean < WINDOW_C.0 { "下" } else { "上" }
            ),
            "空気圧の判断は保留。窓に入ってから見る".to_string(),
        ));
        return out;
    }
    let crown = t.crown_c();
    // The pressure beside the read: inside the range the tread's heat
    // still says which way to go, and the sentence says so.
    let read = |c: f64, high: bool| {
        let (hot, way) = if high {
            ("熱", "高め")
        } else {
            ("冷た", "低め")
        };
        let Some(p) = t.pressure_kpa else {
            return format!("中央が端より {c:.1}°C {hot}く、温度の分布からは空気圧が{way}");
        };
        let (lo, hi) = TARGET_KPA;
        // Against the target as it is written: 179.9 reads 180, inside.
        let p = p.round();
        let range = format!("温間 {p:.0} kPa");
        let target = format!("目安 {lo:.0}〜{hi:.0} kPa");
        // Above the target (true), below it (false) or inside.
        let out = if p > hi {
            Some(true)
        } else if p < lo {
            Some(false)
        } else {
            None
        };
        let tail = match out {
            Some(above) if above == high => {
                let side = if high { "高く" } else { "低く" };
                format!("{range} も{target} より{side}、空気圧が{way}")
            }
            Some(above) => {
                let side = if above { "高い" } else { "低い" };
                format!("{range} は{target} より{side}が、温度の分布からは空気圧が{way}")
            }
            None => format!("{range} は{target} の内でも、温度の分布からは空気圧が{way}"),
        };
        format!("中央が端より {c:.1}°C {hot}い。{tail}")
    };
    // Half a kPa at a time.
    let step = |c: f64| (c.abs() * KPA_PER_C * 2.0).round() / 2.0;
    if crown >= PRESSURE_SPREAD_C {
        out.push((
            "pressure-",
            read(crown, true),
            format!(
                "冷間空気圧を {:.1} kPa 下げる{}",
                step(crown),
                if t.pressure_kpa.is_some_and(|p| p.round() < TARGET_KPA.0) {
                    "。今も目安より低い: 下げる前にタイヤの目安を確かめる"
                } else {
                    ""
                }
            ),
        ));
    } else if crown <= -PRESSURE_SPREAD_C {
        out.push((
            "pressure+",
            read(-crown, false),
            format!(
                "冷間空気圧を {:.1} kPa 上げる{}",
                step(crown),
                if t.pressure_kpa.is_some_and(|p| p.round() > TARGET_KPA.1) {
                    "。今も目安より高い: 上げる前にタイヤの目安を確かめる"
                } else {
                    ""
                }
            ),
        ));
    }
    out
}

/// What the tyres over the laps ask of the setup: the camber and the
/// pressure from each spread, said once for an axle where both wheels ask
/// the same (with the axle's mean), then which end works harder.
pub fn changes(tyres: &[Option<Tyre>; 4]) -> Vec<Change> {
    let mut out = Vec::new();
    for (pair, axle, rear) in [((0, 1), "前輪", false), ((2, 3), "後輪", true)] {
        let each = [pair.0, pair.1].map(|k| tyres[k].map(|t| rules(&t, rear)).unwrap_or_default());
        let both = |kind: &str| each.iter().all(|r| r.iter().any(|x| x.0 == kind));
        let mean = tyres[pair.0].zip(tyres[pair.1]).map(|(a, b)| Tyre {
            outer_c: (a.outer_c + b.outer_c) / 2.0,
            middle_c: (a.middle_c + b.middle_c) / 2.0,
            inner_c: (a.inner_c + b.inner_c) / 2.0,
            pressure_kpa: a
                .pressure_kpa
                .zip(b.pressure_kpa)
                .map(|(a, b)| (a + b) / 2.0),
            worn_pct: None,
        });
        let shared: Vec<(&'static str, String, String)> = mean
            .map(|m| rules(&m, rear))
            .unwrap_or_default()
            .into_iter()
            .filter(|x| both(x.0))
            .collect();
        for (_, symptom, change) in &shared {
            out.push(Change {
                at: axle,
                symptom: format!("左右とも{symptom}"),
                change: change.clone(),
            });
        }
        for (k, r) in [pair.0, pair.1].into_iter().zip(each) {
            for (kind, symptom, change) in r {
                if !shared.iter().any(|x| x.0 == kind) {
                    out.push(Change {
                        at: WHEELS[k].1,
                        symptom,
                        change,
                    });
                }
            }
        }
    }
    let axle = |a: usize, b: usize| Some((tyres[a]?.mean_c() + tyres[b]?.mean_c()) / 2.0);
    if let (Some(f), Some(r)) = (axle(0, 1), axle(2, 3)) {
        if f - r >= AXLE_C {
            out.push(Change {
                at: "前後",
                symptom: format!("前が後ろより {:.0}°C 熱い: 前の仕事が多い", f - r),
                change: "アンダーが強いときだけ、前を柔らかくする".to_string(),
            });
        } else if r - f >= AXLE_C {
            out.push(Change {
                at: "前後",
                symptom: format!("後ろが前より {:.0}°C 熱い: 後ろの仕事が多い", r - f),
                change: "立ち上がりで空転しているときだけ、後ろを柔らかくする".to_string(),
            });
        }
    }
    out
}

/// Where a tyre's temperature sits against [`WINDOW_C`]: below, in, above.
pub fn window(c: f64) -> std::cmp::Ordering {
    if c < WINDOW_C.0 {
        std::cmp::Ordering::Less
    } else if c > WINDOW_C.1 {
        std::cmp::Ordering::Greater
    } else {
        std::cmp::Ordering::Equal
    }
}

#[cfg(test)]
mod tests {
    use std::cmp::Ordering;
    use std::collections::BTreeMap;

    use super::*;

    fn lap(n: i32, temps: [[f64; 3]; 4], kmh: f64) -> LapData {
        let rows = 11;
        let mut channels = BTreeMap::new();
        channels.insert("speed_kmh".to_string(), vec![kmh; rows]);
        for ((w, _), t) in WHEELS.iter().zip(temps) {
            for (k, v) in ["temp_o_c", "temp_m_c", "temp_i_c"].iter().zip(t) {
                channels.insert(format!("{w}{k}"), vec![v; rows]);
            }
            channels.insert(format!("{w}pressure_kpa"), vec![180.0; rows]);
            channels.insert(
                format!("{w}tread_pct"),
                (0..rows).map(|i| 100.0 - 0.1 * i as f64).collect(),
            );
        }
        LapData {
            session: "s".into(),
            lap: n,
            time_s: None,
            length_m: 1000.0,
            source: crate::lap::Source::Lake,
            distance: (0..rows).map(|i| i as f64 * 100.0).collect(),
            time: (0..rows).map(|i| i as f64).collect(),
            channels,
            x: Vec::new(),
            y: Vec::new(),
        }
    }

    const EVEN: [f64; 3] = [88.0, 92.0, 96.0];

    fn said(t: [[f64; 3]; 4]) -> Vec<(&'static str, String)> {
        let l = lap(1, t, 120.0);
        changes(&overall(&tyres(&[&l])))
            .into_iter()
            .map(|c| (c.at, c.change))
            .collect()
    }

    #[test]
    fn each_tyre_by_its_spread() {
        let hot_middle = [86.0, 96.0, 94.0];
        let cold_middle = [86.0, 86.0, 94.0];
        let flat = [90.0, 91.0, 90.5];
        let all_inside = [80.0, 90.0, 99.0];
        let l = lap(3, [hot_middle, cold_middle, flat, all_inside], 120.0);
        let t = tyres(&[&l]);
        assert_eq!(t[0].lap, 3);
        let lf = t[0].tyres[0].unwrap();
        assert_eq!((lf.outer_c, lf.middle_c, lf.inner_c), (86.0, 96.0, 94.0));
        assert_eq!(lf.pressure_kpa, Some(180.0));
        assert!((lf.worn_pct.unwrap() - 1.0).abs() < 1e-9);
        assert_eq!((lf.crown_c(), lf.camber_c(), lf.mean_c()), (6.0, 8.0, 92.0));
        let c = changes(&overall(&t));
        assert_eq!(
            c.iter()
                .map(|c| (c.at, c.change.as_str()))
                .collect::<Vec<_>>(),
            [
                ("左前", "冷間空気圧を 7.0 kPa 下げる"),
                ("右前", "冷間空気圧を 4.5 kPa 上げる"),
                ("右後", "ネガティブキャンバーを 0.2° 減らす"),
            ]
        );
        assert_eq!(
            c[0].symptom,
            "中央が端より 6.0°C 熱い。温間 180 kPa は目安 180〜190 kPa の内でも、温度の分布からは空気圧が高め"
        );
        assert_eq!(
            c[2].symptom,
            "内側と外側の差 19.0°C（目安 0〜8）: 内側だけで走っている"
        );
    }

    #[test]
    fn thresholds_axles_and_cold_tyres() {
        // A crown of 4 °C counts, 3.9 does not; the front camber spread
        // from 4 to 10, the rear from 0 to 8.
        assert_eq!(
            said([[88.0, 96.0, 96.0], [86.0, 93.9, 94.0], EVEN, EVEN]),
            [("左前", "冷間空気圧を 4.5 kPa 下げる".to_string())]
        );
        assert!(
            said([
                [88.0, 92.0, 92.0],
                [86.0, 91.0, 96.0],
                [90.0, 90.0, 90.0],
                [86.0, 90.0, 94.0]
            ])
            .is_empty()
        );
        assert_eq!(
            said([
                [88.0, 92.0, 91.9],
                EVEN,
                [90.0, 90.0, 89.9],
                [86.0, 90.0, 94.1]
            ]),
            [
                ("左前", "ネガティブキャンバーを 0.2° 増やす".to_string()),
                ("左後", "ネガティブキャンバーを 0.2° 増やす".to_string()),
                ("右後", "ネガティブキャンバーを 0.2° 減らす".to_string()),
            ]
        );
        // Both wheels of an axle: one line, with the axle's mean.
        let l = lap(
            1,
            [EVEN, EVEN, [86.0, 95.0, 90.0], [88.0, 97.0, 92.0]],
            120.0,
        );
        let c = changes(&overall(&tyres(&[&l])));
        assert_eq!(c.len(), 1, "{c:?}");
        assert_eq!(
            (c[0].at, c[0].change.as_str()),
            ("後輪", "冷間空気圧を 8.0 kPa 下げる")
        );
        assert_eq!(
            c[0].symptom,
            "左右とも中央が端より 7.0°C 熱い。温間 180 kPa は目安 180〜190 kPa の内でも、温度の分布からは空気圧が高め"
        );
        // Against the target: said so.
        let mut l = lap(
            1,
            [[88.0, 96.0, 96.0], [86.0, 86.0, 94.0], EVEN, EVEN],
            120.0,
        );
        l.channels.insert("lf_pressure_kpa".into(), vec![179.4; 11]);
        l.channels.insert("rf_pressure_kpa".into(), vec![190.6; 11]);
        let c = changes(&overall(&tyres(&[&l])));
        assert_eq!(
            c.iter().map(|c| c.change.as_str()).collect::<Vec<_>>(),
            [
                "冷間空気圧を 4.5 kPa 下げる。今も目安より低い: 下げる前にタイヤの目安を確かめる",
                "冷間空気圧を 4.5 kPa 上げる。今も目安より高い: 上げる前にタイヤの目安を確かめる",
            ]
        );
        // Past the range's edge, the pressure is told beside the read.
        assert_eq!(
            c.iter().map(|c| c.symptom.as_str()).collect::<Vec<_>>(),
            [
                "中央が端より 4.0°C 熱い。温間 179 kPa は目安 180〜190 kPa より低いが、温度の分布からは空気圧が高め",
                "中央が端より 4.0°C 冷たい。温間 191 kPa は目安 180〜190 kPa より高いが、温度の分布からは空気圧が低め",
            ]
        );
        // What reads as the edge is inside.
        l.channels.insert("lf_pressure_kpa".into(), vec![179.6; 11]);
        l.channels.insert("rf_pressure_kpa".into(), vec![190.4; 11]);
        let c = changes(&overall(&tyres(&[&l])));
        assert_eq!(
            c.iter().map(|c| c.symptom.as_str()).collect::<Vec<_>>(),
            [
                "中央が端より 4.0°C 熱い。温間 180 kPa は目安 180〜190 kPa の内でも、温度の分布からは空気圧が高め",
                "中央が端より 4.0°C 冷たい。温間 190 kPa は目安 180〜190 kPa の内でも、温度の分布からは空気圧が低め",
            ]
        );
        assert_eq!(
            c.iter().map(|c| c.change.as_str()).collect::<Vec<_>>(),
            ["冷間空気圧を 4.5 kPa 下げる", "冷間空気圧を 4.5 kPa 上げる"]
        );
        // At the edge on the heat's own side: still inside.
        l.channels.insert("lf_pressure_kpa".into(), vec![190.4; 11]);
        l.channels.insert("rf_pressure_kpa".into(), vec![179.6; 11]);
        let c = changes(&overall(&tyres(&[&l])));
        assert_eq!(
            c.iter().map(|c| c.symptom.as_str()).collect::<Vec<_>>(),
            [
                "中央が端より 4.0°C 熱い。温間 190 kPa は目安 180〜190 kPa の内でも、温度の分布からは空気圧が高め",
                "中央が端より 4.0°C 冷たい。温間 180 kPa は目安 180〜190 kPa の内でも、温度の分布からは空気圧が低め",
            ]
        );
        // The pressure past the range the same way as the heat: both said.
        l.channels.insert("lf_pressure_kpa".into(), vec![190.6; 11]);
        l.channels.insert("rf_pressure_kpa".into(), vec![179.4; 11]);
        let c = changes(&overall(&tyres(&[&l])));
        assert_eq!(
            c.iter().map(|c| c.symptom.as_str()).collect::<Vec<_>>(),
            [
                "中央が端より 4.0°C 熱い。温間 191 kPa も目安 180〜190 kPa より高く、空気圧が高め",
                "中央が端より 4.0°C 冷たい。温間 179 kPa も目安 180〜190 kPa より低く、空気圧が低め",
            ]
        );
        // Out of the window: the pressure waits.
        let cold = [70.0, 80.0, 74.0];
        assert_eq!(
            said([cold, EVEN, EVEN, EVEN])[..1],
            [("左前", "空気圧の判断は保留。窓に入ってから見る".to_string())]
        );
        let l = lap(1, [cold, EVEN, EVEN, EVEN], 120.0);
        assert_eq!(
            changes(&overall(&tyres(&[&l])))[0].symptom,
            "平均 75°C で窓（80〜100°C）の下"
        );
        let l = lap(1, [[100.0, 104.0, 108.0], EVEN, EVEN, EVEN], 120.0);
        assert_eq!(
            changes(&overall(&tyres(&[&l])))[0].symptom,
            "平均 104°C で窓（80〜100°C）の上"
        );
    }

    #[test]
    fn the_end_of_the_car_that_works_harder() {
        let hot = [92.0, 96.0, 100.0];
        let warm = [84.0, 88.0, 92.0];
        let at = |t: [[f64; 3]; 4]| {
            let l = lap(1, t, 120.0);
            changes(&overall(&tyres(&[&l])))
                .iter()
                .map(|c| c.symptom.clone())
                .collect::<Vec<_>>()
        };
        let rear_warm = [86.0, 88.0, 90.0];
        let rear_hot = [94.0, 96.0, 98.0];
        assert_eq!(
            at([hot, hot, rear_warm, rear_warm]),
            ["前が後ろより 8°C 熱い: 前の仕事が多い"]
        );
        assert_eq!(
            at([warm, warm, rear_hot, rear_hot]),
            ["後ろが前より 8°C 熱い: 後ろの仕事が多い"]
        );
        let barely = [86.1, 88.1, 90.1];
        assert!(at([hot, hot, barely, barely]).is_empty(), "7.9 °C is not");
    }

    #[test]
    fn read_on_track_and_over_the_laps() {
        // In the pits nothing is read.
        let l = lap(1, [EVEN; 4], MIN_KMH - 1.0);
        assert!(tyres(&[&l])[0].tyres.iter().all(Option::is_none));
        let l = lap(1, [EVEN; 4], MIN_KMH);
        assert!(tyres(&[&l])[0].tyres.iter().all(Option::is_some));
        // Without a temperature, no tyre; without pressure the hot one.
        let mut l = lap(1, [EVEN; 4], 120.0);
        l.channels.remove("lf_temp_i_c");
        l.channels.remove("rf_pressure_kpa");
        l.channels.insert("rf_hot_kpa".into(), vec![170.0; 11]);
        l.channels.remove("lr_tread_pct");
        let t = tyres(&[&l]);
        assert!(t[0].tyres[0].is_none());
        assert_eq!(t[0].tyres[1].unwrap().pressure_kpa, Some(170.0));
        assert_eq!(t[0].tyres[2].unwrap().worn_pct, None);
        // Over the laps: the mean of those that have it.
        let a = lap(1, [[80.0, 84.0, 88.0]; 4], 120.0);
        let b = lap(2, [[90.0, 94.0, 98.0]; 4], 120.0);
        let all = overall(&tyres(&[&a, &b, &l]));
        assert_eq!(all[0].unwrap().middle_c, 89.0);
        assert_eq!(
            all[1].unwrap().pressure_kpa,
            Some((180.0 + 180.0 + 170.0) / 3.0)
        );
        assert_eq!(overall(&[]), [None; 4]);
        // Time-weighted: a row twice as long counts twice.
        let mut l = lap(1, [EVEN; 4], 120.0);
        l.time = vec![0.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0];
        l.channels.get_mut("lf_temp_m_c").unwrap()[0] = 82.0;
        assert_eq!(
            tyres(&[&l])[0].tyres[0].unwrap().middle_c,
            (82.0 * 2.0 + 92.0 * 9.0) / 11.0
        );
        // With lateral G, the corners only (from 0.8 G either way).
        let mut l = lap(1, [EVEN; 4], 120.0);
        l.channels.insert(
            "lat_g".into(),
            vec![0.79, -0.8, 0.8, 1.2, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        );
        let m = l.channels.get_mut("lf_temp_m_c").unwrap();
        m[0] = 50.0;
        m[1] = 80.0;
        m[2] = 90.0;
        m[3] = 100.0;
        assert_eq!(tyres(&[&l])[0].tyres[0].unwrap().middle_c, 90.0);
        assert_eq!(worn(&[f64::NAN, 50.0, 49.0, f64::NAN]), Some(1.0));
        assert_eq!(worn(&[50.0]), Some(0.0));
        assert_eq!(worn(&[]), None);
        assert_eq!(
            [79.9, 80.0, 100.0, 100.1].map(window),
            [
                Ordering::Less,
                Ordering::Equal,
                Ordering::Equal,
                Ordering::Greater
            ]
        );
    }
}
