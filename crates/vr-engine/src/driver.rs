//! Everything about one car — anyone's: who, where, how fast, which tyres,
//! how many stops and how long the stint, and how it compares with yours.

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};
use vr_core::{CarState, Frame, TrackSurface};

use crate::render::fmt_lap;
use crate::report::{CarRef, GapInfo, LapRecord, LapTrend, Meta};
use crate::state::{RaceState, car_ref, is_multi_class};
use crate::{ApiError, ApiResult};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DriverParams {
    /// Which car: its number (`23`, `#23`), `ahead`, `behind`, `leader`, a
    /// place (`p3`, class place in multi-class), `me`, or part of the
    /// driver's name. Default: the car ahead.
    pub car: Option<String>,
    /// The latest N laps (default 5).
    pub laps: Option<usize>,
}

/// One car, as fully as the game tells it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DriverReport {
    pub meta: Meta,
    pub car: Option<CarRef>,
    #[serde(default)]
    pub is_player: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub car_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub laps_completed: Option<i32>,
    /// Share of the lap driven, 0..1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lap_pct: Option<f64>,
    #[serde(default)]
    pub on_pit_road: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<TrackSurface>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed_kmh: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_lap_s: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub best_lap_s: Option<f64>,
    /// Mean of the clean laps (no pits, cautions or offs; not the first).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avg_clean_lap_s: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trend: Option<LapTrend>,
    /// The latest laps, oldest first.
    #[serde(default)]
    pub recent_laps: Vec<LapRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap_to_leader_s: Option<f64>,
    /// Against you (none for your own car).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_you: Option<GapInfo>,
    /// Is it ahead of you on the road (places or progress)?
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ahead_of_you: Option<bool>,
    /// Its mean clean lap minus yours: negative is faster than you.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pace_vs_you_s: Option<f64>,
    /// Visits to the pits seen this session.
    #[serde(default)]
    pub pit_stops: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_pit_lap: Option<i32>,
    /// Laps since the last stop (or the start).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stint_laps: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tyre_compound: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sector_s: Vec<Option<f64>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub best_sector_s: Vec<Option<f64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid_position: Option<u32>,
    /// Places won since the start: positive is forward.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub places_gained: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub laps_led: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p2p_left: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p2p_active: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fast_repairs_used: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retired: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub out_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lap_invalid: Option<bool>,
}

/// The car a driver means: a number, `ahead`, `behind`, `leader`, `me`, a
/// place (`p3`), or part of a driver's name.
pub fn find_car<'a>(st: &RaceState, f: &'a Frame, spec: &str) -> ApiResult<&'a CarState> {
    let spec = spec.trim();
    let lower = spec.to_lowercase();
    let not_found = || {
        let num = spec.trim_start_matches('#');
        ApiError::NotFound(
            if !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit()) {
                format!("car #{num}")
            } else {
                format!("car `{spec}`")
            },
        )
    };
    let by_idx = |idx: usize| f.cars.iter().find(|c| c.idx == idx);
    match lower.as_str() {
        "" | "me" | "you" | "player" => return f.player_car().ok_or_else(not_found),
        "ahead" | "front" => {
            let g = st.adjacent(f, -1).ok_or_else(not_found)?;
            return by_idx(g.car.idx).ok_or_else(not_found);
        }
        "behind" | "back" => {
            let g = st.adjacent(f, 1).ok_or_else(not_found)?;
            return by_idx(g.car.idx).ok_or_else(not_found);
        }
        _ => {}
    }
    let multi = is_multi_class(f);
    let class = f.player_car().and_then(|p| p.class_id);
    let place = |n: u32| {
        f.cars.iter().find(|c| {
            if multi && class.is_some() {
                c.class_id == class && c.class_position == Some(n)
            } else {
                c.position == Some(n)
            }
        })
    };
    if lower == "leader" || lower == "first" {
        return place(1).ok_or_else(not_found);
    }
    if let Some(n) = lower.strip_prefix('p').and_then(|n| n.parse::<u32>().ok()) {
        return place(n).ok_or_else(not_found);
    }
    let num = spec.trim_start_matches('#');
    if let Some(c) = f.cars.iter().find(|c| c.number == num) {
        return Ok(c);
    }
    // Part of a name, when it names one driver only.
    let named: Vec<&CarState> = f
        .cars
        .iter()
        .filter(|c| c.driver.to_lowercase().contains(&lower))
        .collect();
    match named.as_slice() {
        [one] => Ok(one),
        [] => Err(not_found()),
        many => Err(ApiError::NotFound(format!(
            "`{spec}` names {} drivers: {}",
            many.len(),
            many.iter()
                .map(|c| format!("#{} {}", c.number, c.driver))
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

/// Stops from the laps: each run of laps through the pits is one stop.
fn stops(laps: &[LapRecord]) -> (u32, Option<i32>) {
    let mut n = 0;
    let mut last = None;
    let mut was = false;
    for l in laps {
        if l.pit && !was {
            n += 1;
            last = Some(l.lap);
        }
        was = l.pit;
    }
    (n, last)
}

impl RaceState {
    pub(crate) fn driver_report(&self, p: &DriverParams) -> ApiResult<DriverReport> {
        let meta = self.meta();
        let Some(f) = self.frame() else {
            return Ok(DriverReport::empty(meta));
        };
        // The car asked about, or the one ahead: the usual question.
        let c = find_car(self, f, p.car.as_deref().unwrap_or("ahead"))?;
        let player = f.player_car();
        let is_player = player.is_some_and(|me| me.idx == c.idx) || c.is_player;
        let laps = self.car_laps(c.idx);
        let (pit_stops, last_pit_lap) = stops(&laps);
        let avg = self.avg_clean_lap(c.idx);
        let mine = player.and_then(|me| self.avg_clean_lap(me.idx));
        let to_you = player
            .filter(|_| !is_player)
            .map(|me| self.gap_between(f, me, c));
        let ahead_of_you =
            player
                .filter(|_| !is_player)
                .and_then(|me| match (c.position, me.position) {
                    (Some(a), Some(b)) => Some(a < b),
                    _ => None,
                });
        let n = p.laps.unwrap_or(5);
        let recent_laps = laps[laps.len().saturating_sub(n)..].to_vec();
        Ok(DriverReport {
            meta,
            car: Some(car_ref(c)),
            is_player,
            car_name: c.car_name.clone(),
            team: c.team.clone(),
            rating: c.rating,
            license: c.extra.license.clone(),
            laps_completed: c.laps_completed,
            lap_pct: c.lap_dist_pct,
            on_pit_road: c.on_pit_road,
            surface: Some(c.surface),
            speed_kmh: c.extra.speed_mps.map(|v| v * 3.6),
            last_lap_s: c.last_lap_s.filter(|t| *t > 0.0),
            // The game may have seen laps from before we were reading.
            best_lap_s: laps
                .iter()
                .filter(|l| !l.invalid)
                .filter_map(|l| l.time_s)
                .chain(c.best_lap_s.filter(|t| *t > 0.0))
                .min_by(f64::total_cmp),
            avg_clean_lap_s: avg,
            trend: LapTrend::of(&laps),
            recent_laps,
            gap_to_leader_s: c.gap_to_leader_s,
            to_you,
            ahead_of_you,
            pace_vs_you_s: avg.zip(mine).filter(|_| !is_player).map(|(a, b)| a - b),
            pit_stops,
            last_pit_lap,
            stint_laps: c
                .laps_completed
                .map(|done| done - last_pit_lap.unwrap_or(0)),
            tyre_compound: c.extra.tyre_compound.clone(),
            sector_s: c.extra.sector_s.clone(),
            best_sector_s: c.extra.best_sector_s.clone(),
            grid_position: c.extra.grid_position,
            places_gained: c
                .extra
                .grid_position
                .zip(c.position)
                .map(|(g, p)| g as i32 - p as i32),
            laps_led: c.extra.laps_led,
            p2p_left: c.extra.p2p_count,
            p2p_active: c.extra.p2p_active,
            fast_repairs_used: c.extra.fast_repairs_used,
            retired: c.extra.retired,
            out_reason: c.extra.out_reason.clone(),
            lap_invalid: c.extra.lap_invalidated,
        })
    }
}

impl DriverReport {
    fn empty(meta: Meta) -> Self {
        Self {
            meta,
            car: None,
            is_player: false,
            car_name: None,
            team: None,
            rating: None,
            license: None,
            laps_completed: None,
            lap_pct: None,
            on_pit_road: false,
            surface: None,
            speed_kmh: None,
            last_lap_s: None,
            best_lap_s: None,
            avg_clean_lap_s: None,
            trend: None,
            recent_laps: Vec::new(),
            gap_to_leader_s: None,
            to_you: None,
            ahead_of_you: None,
            pace_vs_you_s: None,
            pit_stops: 0,
            last_pit_lap: None,
            stint_laps: None,
            tyre_compound: None,
            sector_s: Vec::new(),
            best_sector_s: Vec::new(),
            grid_position: None,
            places_gained: None,
            laps_led: None,
            p2p_left: None,
            p2p_active: None,
            fast_repairs_used: None,
            retired: None,
            out_reason: None,
            lap_invalid: None,
        }
    }

    pub fn to_text(&self) -> String {
        let mut out = format!("{}\n", crate::render::meta_line(&self.meta));
        let Some(c) = &self.car else {
            out.push_str("no car\n");
            return out;
        };
        let lap = |s: Option<f64>| s.map_or("--".to_string(), fmt_lap);
        let mut head = format!("#{} {}", c.number, c.driver);
        if self.is_player {
            head.push_str(" (you)");
        }
        if let Some(p) = c.position {
            let _ = write!(head, " | P{p}");
        }
        if let (Some(cp), Some(cls)) = (c.class_position, &c.class_name) {
            let _ = write!(head, " (P{cp} {cls})");
        }
        for (label, v) in [
            ("car", &self.car_name),
            ("team", &self.team),
            ("licence", &self.license),
        ] {
            if let Some(v) = v {
                let _ = write!(head, " | {label} {v}");
            }
        }
        if let Some(r) = self.rating {
            let _ = write!(head, " | rating {r}");
        }
        let _ = writeln!(out, "{head}");
        let mut now = String::new();
        if let Some(l) = self.laps_completed {
            let _ = write!(now, "laps {l}");
        }
        if let Some(p) = self.lap_pct {
            let _ = write!(now, " ({:.0}% of the lap)", p * 100.0);
        }
        if self.on_pit_road {
            now.push_str(" | ON PIT ROAD");
        }
        if let Some(v) = self.speed_kmh {
            let _ = write!(now, " | {v:.0} km/h");
        }
        if let Some(t) = &self.tyre_compound {
            let _ = write!(now, " | tyres {t}");
        }
        if self.retired == Some(true) {
            let _ = write!(
                now,
                " | OUT{}",
                self.out_reason
                    .as_ref()
                    .map(|r| format!(" ({r})"))
                    .unwrap_or_default()
            );
        }
        if self.lap_invalid == Some(true) {
            now.push_str(" | lap invalid");
        }
        let _ = writeln!(out, "{}", now.trim_start_matches(" | "));
        let _ = writeln!(
            out,
            "pace: last {} | best {} | avg clean {}{}",
            lap(self.last_lap_s),
            lap(self.best_lap_s),
            lap(self.avg_clean_lap_s),
            self.pace_vs_you_s
                .map(|d| format!(" | {d:+.2}s/lap against yours"))
                .unwrap_or_default()
        );
        if let Some(t) = &self.trend {
            let _ = writeln!(
                out,
                "trend: L{}-L{} {} -> L{}-L{} {} ({:+.2}s/lap)",
                t.early_laps.0,
                t.early_laps.1,
                fmt_lap(t.early_s),
                t.recent_laps.0,
                t.recent_laps.1,
                fmt_lap(t.recent_s),
                t.recent_s - t.early_s
            );
        }
        if let Some(g) = &self.to_you {
            let side = match self.ahead_of_you {
                Some(true) => "ahead of you",
                Some(false) => "behind you",
                None => "from you",
            };
            let gap = match (g.laps, g.gap_s) {
                (l, _) if l >= 1 => format!("{l} lap(s)"),
                (_, Some(s)) => format!("{s:.2}s"),
                _ => "--".to_string(),
            };
            let mut line = format!("{gap} {side}");
            if let Some(t) = g.trend_s_per_lap {
                let _ = write!(line, " ({t:+.2}s/lap)");
            }
            if let Some(l) = g.live_s {
                let _ = write!(line, " | now {l:.2}s");
            }
            let _ = writeln!(out, "{line}");
        }
        let _ = writeln!(
            out,
            "stops {}{}{}",
            self.pit_stops,
            self.last_pit_lap
                .map(|l| format!(" (last on lap {l})"))
                .unwrap_or_default(),
            self.stint_laps
                .map(|l| format!(" | stint {l} laps"))
                .unwrap_or_default()
        );
        let mut more = Vec::new();
        if let Some(g) = self.grid_position {
            more.push(format!(
                "started P{g}{}",
                self.places_gained
                    .map(|d| format!(" ({d:+})"))
                    .unwrap_or_default()
            ));
        }
        if let Some(l) = self.laps_led.filter(|l| *l > 0) {
            more.push(format!("led {l} laps"));
        }
        if let Some(p) = self.p2p_left {
            more.push(format!(
                "push-to-pass {p}{}",
                if self.p2p_active == Some(true) {
                    " ON"
                } else {
                    ""
                }
            ));
        }
        if let Some(r) = self.fast_repairs_used {
            more.push(format!("fast repairs used {r}"));
        }
        if !more.is_empty() {
            let _ = writeln!(out, "{}", more.join(" | "));
        }
        if !self.sector_s.is_empty() {
            let s: Vec<String> = self.sector_s.iter().map(|s| lap(*s)).collect();
            let b: Vec<String> = self.best_sector_s.iter().map(|s| lap(*s)).collect();
            let _ = writeln!(out, "sectors last {} | best {}", s.join(" "), b.join(" "));
        }
        for l in &self.recent_laps {
            let mut tags = Vec::new();
            if l.pit {
                tags.push("pit");
            }
            if l.caution {
                tags.push("caution");
            }
            if l.invalid {
                tags.push("invalid");
            }
            let _ = writeln!(
                out,
                "L{} {}{}{}",
                l.lap,
                lap(l.time_s),
                l.position.map(|p| format!(" P{p}")).unwrap_or_default(),
                if tags.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", tags.join(", "))
                }
            );
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lap(lap: i32, pit: bool) -> LapRecord {
        LapRecord {
            lap,
            time_s: Some(90.0),
            fuel_used_l: None,
            pit,
            caution: false,
            position: None,
            session_time_s: 0.0,
            invalid: false,
        }
    }

    #[test]
    fn a_stop_is_a_run_of_laps_through_the_pits() {
        assert_eq!(stops(&[]), (0, None));
        assert_eq!(
            stops(&[lap(1, false), lap(2, true), lap(3, true), lap(4, false)]),
            (1, Some(2))
        );
        assert_eq!(
            stops(&[lap(1, true), lap(2, false), lap(3, true)]),
            (2, Some(3))
        );
    }
}
