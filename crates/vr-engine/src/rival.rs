//! The car the driver races against, followed through the race: named once
//! (`vr rival 12`), then in the live values (`rival_*`) and told each lap.

use serde::{Deserialize, Serialize};
use vr_core::{CarState, Frame, SessionKind};

use crate::driver::find_car;
use crate::report::{CarRef, GapInfo, Meta};
use crate::state::{RaceState, car_ref, is_multi_class};
use crate::{ApiError, ApiResult};

/// Which car to follow, as `vr driver` takes it: a number, `ahead`,
/// `behind`, `leader`, a place (`p3`) or part of a name. A number stays the
/// same car; `ahead` is whoever is ahead at the moment. `None`, empty, `off`
/// or `none` stops following.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RivalParams {
    pub car: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RivalReport {
    pub meta: Meta,
    /// As it was named.
    pub spec: Option<String>,
    /// The car it is at the moment, where there is one.
    pub car: Option<CarRef>,
}

impl RivalReport {
    pub fn to_text(&self) -> String {
        match (&self.spec, &self.car) {
            (None, _) => "no rival followed\n".to_string(),
            (Some(s), None) => format!("rival `{s}`: not in the race now\n"),
            (Some(s), Some(c)) => format!("rival `{s}`: #{} {}\n", c.number, c.driver),
        }
    }
}

/// The rival now: the car, how far apart, and seconds it is ahead (negative:
/// behind).
pub(crate) struct Rival<'a> {
    pub car: &'a CarState,
    pub gap: GapInfo,
    pub ahead_s: Option<f64>,
    /// In class, in a multi-class race.
    pub place: Option<u32>,
}

impl RaceState {
    /// Follows `p.car` from now on, or stops.
    pub fn set_rival(&mut self, p: &RivalParams) -> ApiResult<RivalReport> {
        let spec = p
            .car
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !["off", "none"].contains(&s.to_lowercase().as_str()))
            .map(str::to_string);
        if let (Some(s), Some(f)) = (&spec, self.frame()) {
            let c = find_car(self, f, s)?;
            if f.player_car().is_some_and(|me| me.idx == c.idx) || c.is_player {
                return Err(ApiError::Other("the rival cannot be you".into()));
            }
        }
        self.rival = spec;
        Ok(self.rival_report())
    }

    pub fn rival_report(&self) -> RivalReport {
        let car = self
            .frame()
            .and_then(|f| self.rival_now(f))
            .map(|r| car_ref(r.car));
        RivalReport {
            meta: self.meta(),
            spec: self.rival.clone(),
            car,
        }
    }

    pub(crate) fn rival_now<'a>(&self, f: &'a Frame) -> Option<Rival<'a>> {
        let c = find_car(self, f, self.rival.as_deref()?).ok()?;
        let me = f.player_car()?;
        if me.idx == c.idx || c.is_player {
            return None;
        }
        let gap = self.gap_between(f, me, c);
        let ahead = c.position.zip(me.position).map(|(a, b)| a < b);
        // Outside a race the gap is a best-lap difference, not track
        // separation: it gets no side.
        let race = f.session.kind == SessionKind::Race;
        let ahead_s = gap
            .gap_s
            .zip(ahead)
            .filter(|_| race)
            .map(|(g, a)| if a { g } else { -g });
        let place = if is_multi_class(f) {
            c.class_position
        } else {
            c.position
        };
        Some(Rival {
            car: c,
            gap,
            ahead_s,
            place,
        })
    }
}
