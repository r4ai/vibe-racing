//! One consistent copy of what the game shared, and the views into it that
//! the conversion reads: the same for both games.

use std::collections::HashMap;

use vr_core::layout::View;

use crate::layout::{
    Flavor, Isi, LMU_MAX_VEHICLES, LMU_OBJECT, RF2_EXTENDED, RF2_MAX_VEHICLES, RF2_PIT_INFO,
    RF2_RULES, RF2_SCORING, RF2_TELEMETRY, RF2_WEATHER,
};

/// The rF2 plugin's buffers, each as copied (empty when not mapped).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rf2Bytes {
    pub telemetry: Vec<u8>,
    pub scoring: Vec<u8>,
    pub rules: Vec<u8>,
    pub extended: Vec<u8>,
    pub pit_info: Vec<u8>,
    pub weather: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Snapshot {
    /// The whole `LMU_Data` mapping.
    Lmu(Vec<u8>),
    Rf2(Rf2Bytes),
}

/// The views the conversion reads.
#[derive(Debug, Clone)]
pub struct Parts<'a> {
    pub isi: Isi,
    /// `ScoringInfoV01`.
    pub info: View<'a>,
    /// `VehicleScoringInfoV01` of each car in the session.
    pub vehicles: Vec<View<'a>>,
    /// `TelemInfoV01` by slot id (`mID`).
    pub telemetry: HashMap<i32, View<'a>>,
    /// The player's `TelemInfoV01`.
    pub player_telem: Option<View<'a>>,
    /// LMU only.
    pub generic: Option<View<'a>>,
    pub paths: Option<View<'a>>,
    /// The results stream text (LMU).
    pub stream: Option<String>,
    /// rF2 plugin only.
    pub rules: Option<View<'a>>,
    pub extended: Option<View<'a>>,
    pub pit_info: Option<View<'a>>,
    pub weather: Option<View<'a>>,
}

fn count(n: Option<i64>, max: usize) -> usize {
    n.and_then(|n| usize::try_from(n).ok())
        .unwrap_or(0)
        .min(max)
}

fn some_view<'a>(layout: &'a vr_core::layout::Layout, bytes: &'a [u8]) -> Option<View<'a>> {
    (!bytes.is_empty()).then(|| View::new(layout, bytes))
}

impl Snapshot {
    pub fn flavor(&self) -> Flavor {
        match self {
            Self::Lmu(_) => Flavor::Lmu,
            Self::Rf2(_) => Flavor::Rf2,
        }
    }

    pub fn parts(&self) -> Option<Parts<'_>> {
        match self {
            Self::Lmu(b) => lmu(b),
            Self::Rf2(b) => rf2(b),
        }
    }
}

fn by_id<'a>(views: Vec<View<'a>>) -> HashMap<i32, View<'a>> {
    views
        .into_iter()
        .filter_map(|v| Some((v.i32("mID")?, v)))
        .collect()
}

fn lmu(b: &[u8]) -> Option<Parts<'_>> {
    let o = View::new(&LMU_OBJECT, b);
    let info = o.sub("scoring.scoringInfo")?;
    let n = count(info.i64("mNumVehicles"), LMU_MAX_VEHICLES);
    let vehicles: Vec<View<'_>> = (0..n)
        .filter_map(|i| o.sub(&format!("scoring.vehScoringInfo[{i}]")))
        .collect();
    let active = count(o.i64("telemetry.activeVehicles"), LMU_MAX_VEHICLES);
    let telem: Vec<View<'_>> = (0..active)
        .filter_map(|i| o.sub(&format!("telemetry.telemInfo[{i}]")))
        .collect();
    let player_telem = (o.bool("telemetry.playerHasVehicle") == Some(true))
        .then(|| o.i64("telemetry.playerVehicleIdx"))
        .flatten()
        .and_then(|i| usize::try_from(i).ok())
        .filter(|i| *i < active)
        .and_then(|i| o.sub(&format!("telemetry.telemInfo[{i}]")));
    let stream_len = count(o.i64("scoring.scoringStreamSize"), 65536);
    let stream = o
        .text("scoring.scoringStream")
        .map(|s| s.chars().take(stream_len).collect::<String>())
        .filter(|s| !s.is_empty());
    Some(Parts {
        isi: Isi::of(Flavor::Lmu),
        info,
        vehicles,
        telemetry: by_id(telem),
        player_telem,
        generic: o.sub("generic"),
        paths: o.sub("paths"),
        stream,
        rules: None,
        extended: None,
        pit_info: None,
        weather: None,
    })
}

fn rf2(b: &Rf2Bytes) -> Option<Parts<'_>> {
    let s = View::new(&RF2_SCORING, &b.scoring);
    let info = s.sub("mScoringInfo")?;
    let n = count(info.i64("mNumVehicles"), RF2_MAX_VEHICLES);
    let vehicles: Vec<View<'_>> = (0..n)
        .filter_map(|i| s.sub(&format!("mVehicles[{i}]")))
        .collect();
    let t = View::new(&RF2_TELEMETRY, &b.telemetry);
    let tn = count(t.i64("mNumVehicles"), RF2_MAX_VEHICLES);
    let telemetry = by_id(
        (0..tn)
            .filter_map(|i| t.sub(&format!("mVehicles[{i}]")))
            .collect(),
    );
    let player_telem = vehicles
        .iter()
        .find(|v| v.bool("mIsPlayer") == Some(true))
        .and_then(|v| v.i32("mID"))
        .and_then(|id| telemetry.get(&id).copied());
    Some(Parts {
        isi: Isi::of(Flavor::Rf2),
        info,
        vehicles,
        telemetry,
        player_telem,
        generic: None,
        paths: None,
        stream: None,
        rules: some_view(&RF2_RULES, &b.rules),
        extended: some_view(&RF2_EXTENDED, &b.extended),
        pit_info: some_view(&RF2_PIT_INFO, &b.pit_info),
        weather: some_view(&RF2_WEATHER, &b.weather),
    })
}

/// Writes test images of both games.
#[cfg(test)]
pub mod testutil {
    use vr_core::layout::{Layout, Writer};

    use super::*;
    use crate::layout::{LMU_TELEM, LMU_VEHICLE, RF2_TELEM, RF2_VEHICLE};

    /// One car as both structs.
    pub struct Car {
        pub scoring: Writer<'static>,
        pub telem: Writer<'static>,
    }

    impl Car {
        pub fn new(flavor: Flavor, id: i32) -> Self {
            let (v, t): (&'static Layout, &'static Layout) = match flavor {
                Flavor::Lmu => (&LMU_VEHICLE, &LMU_TELEM),
                Flavor::Rf2 => (&RF2_VEHICLE, &RF2_TELEM),
            };
            let mut scoring = Writer::new(v);
            scoring.set("mID", f64::from(id));
            let mut telem = Writer::new(t);
            telem.set("mID", f64::from(id));
            Self { scoring, telem }
        }
    }

    /// The scoring info and the cars of a session, as either game writes them.
    pub struct Image {
        pub flavor: Flavor,
        pub info: Writer<'static>,
        pub cars: Vec<Car>,
        /// Index into `cars` of the player.
        pub player: Option<usize>,
        pub rf2_extra: Rf2Bytes,
    }

    impl Image {
        pub fn new(flavor: Flavor) -> Self {
            Self {
                flavor,
                info: Writer::new(Isi::of(flavor).info),
                cars: Vec::new(),
                player: None,
                rf2_extra: Rf2Bytes::default(),
            }
        }

        pub fn car(&mut self, i: usize) -> &mut Car {
            &mut self.cars[i]
        }

        pub fn add(&mut self, id: i32) -> usize {
            self.cars.push(Car::new(self.flavor, id));
            self.cars.len() - 1
        }

        pub fn snapshot(&self) -> Snapshot {
            let n = self.cars.len() as f64;
            match self.flavor {
                Flavor::Lmu => {
                    let mut o = Writer::new(&LMU_OBJECT);
                    o.bytes("scoring.scoringInfo", &self.info.bytes);
                    o.set("scoring.scoringInfo.mNumVehicles", n);
                    o.set("telemetry.activeVehicles", n);
                    for (i, c) in self.cars.iter().enumerate() {
                        o.bytes(&format!("scoring.vehScoringInfo[{i}]"), &c.scoring.bytes);
                        let player = Some(i) == self.player;
                        o.set(
                            &format!("scoring.vehScoringInfo[{i}].mIsPlayer"),
                            f64::from(u8::from(player)),
                        );
                        // Telemetry in another order than scoring, as the game may.
                        let t = self.cars.len() - 1 - i;
                        o.bytes(&format!("telemetry.telemInfo[{t}]"), &c.telem.bytes);
                        if player {
                            o.set("telemetry.playerVehicleIdx", t as f64);
                            o.set("telemetry.playerHasVehicle", 1.0);
                        }
                    }
                    Snapshot::Lmu(o.bytes)
                }
                Flavor::Rf2 => {
                    let mut s = Writer::new(&RF2_SCORING);
                    s.bytes("mScoringInfo", &self.info.bytes);
                    s.set("mScoringInfo.mNumVehicles", n);
                    let mut t = Writer::new(&RF2_TELEMETRY);
                    t.set("mNumVehicles", n);
                    for (i, c) in self.cars.iter().enumerate() {
                        s.bytes(&format!("mVehicles[{i}]"), &c.scoring.bytes);
                        s.set(
                            &format!("mVehicles[{i}].mIsPlayer"),
                            f64::from(u8::from(Some(i) == self.player)),
                        );
                        let ti = self.cars.len() - 1 - i;
                        t.bytes(&format!("mVehicles[{ti}]"), &c.telem.bytes);
                    }
                    Snapshot::Rf2(Rf2Bytes {
                        telemetry: t.bytes,
                        scoring: s.bytes,
                        ..self.rf2_extra.clone()
                    })
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testutil::Image;
    use super::*;

    #[test]
    fn both_games_give_the_same_parts() {
        for flavor in [Flavor::Lmu, Flavor::Rf2] {
            let mut img = Image::new(flavor);
            img.info.text("mTrackName", "Le Mans");
            for id in [7, 3] {
                let i = img.add(id);
                img.car(i).scoring.text("mDriverName", &format!("D{id}"));
                img.car(i).telem.set("mFuel", f64::from(id));
            }
            img.player = Some(1);
            let snap = img.snapshot();
            assert_eq!(snap.flavor(), flavor);
            let p = snap.parts().unwrap();
            assert_eq!(p.info.text("mTrackName").as_deref(), Some("Le Mans"));
            assert_eq!(p.vehicles.len(), 2);
            assert_eq!(p.vehicles[1].text("mDriverName").as_deref(), Some("D3"));
            assert_eq!(p.telemetry[&7].f64("mFuel"), Some(7.0));
            assert_eq!(
                p.player_telem.unwrap().f64("mFuel"),
                Some(3.0),
                "{flavor:?}"
            );
            assert_eq!(p.generic.is_some(), flavor == Flavor::Lmu);
            assert!(p.rules.is_none());
        }
    }

    #[test]
    fn no_player_no_player_telemetry() {
        for flavor in [Flavor::Lmu, Flavor::Rf2] {
            let mut img = Image::new(flavor);
            img.add(1);
            let snap = img.snapshot();
            assert!(snap.parts().unwrap().player_telem.is_none());
        }
        // Too short for the scoring info.
        assert!(Snapshot::Lmu(vec![0; 100]).parts().is_none());
        assert!(Snapshot::Rf2(Rf2Bytes::default()).parts().is_none());
    }

    #[test]
    fn counts_are_capped() {
        let mut img = Image::new(Flavor::Rf2);
        img.add(1);
        let Snapshot::Rf2(mut b) = img.snapshot() else {
            unreachable!()
        };
        let mut w = vr_core::layout::Writer::new(&RF2_SCORING);
        w.bytes = b.scoring.clone();
        w.set("mScoringInfo.mNumVehicles", 1000.0);
        b.scoring = w.bytes;
        let snap = Snapshot::Rf2(b);
        assert_eq!(snap.parts().unwrap().vehicles.len(), RF2_MAX_VEHICLES);
        assert_eq!(count(Some(-3), 10), 0);
    }

    #[test]
    fn lmu_player_index_and_results_stream() {
        let mut img = Image::new(Flavor::Lmu);
        img.add(1);
        img.player = Some(0);
        let Snapshot::Lmu(bytes) = img.snapshot() else {
            unreachable!()
        };
        let mut w = vr_core::layout::Writer::new(&LMU_OBJECT);
        w.bytes = bytes;
        w.text("scoring.scoringStream", "<Results>");
        w.set("scoring.scoringStreamSize", 4.0);
        let snap = Snapshot::Lmu(w.bytes.clone());
        let p = snap.parts().unwrap();
        assert_eq!(p.stream.as_deref(), Some("<Res"));
        assert!(p.player_telem.is_some());
        // An index past the cars that have telemetry is no player.
        w.set("telemetry.playerVehicleIdx", 1.0);
        let snap = Snapshot::Lmu(w.bytes);
        assert!(snap.parts().unwrap().player_telem.is_none());
    }
}
