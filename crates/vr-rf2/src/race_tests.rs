//! A two-class race written into both games' structs and read by the
//! analysis, to show that what the adapter passes on (laps, places, gaps,
//! sectors, fuel, flags, pit stops) is what the engine needs.

use vr_core::{Capabilities, Flag};
use vr_engine::{
    EventKind, FuelBasis, GapMode, RaceApi, RaceState, SectorBasis, SectorsParams, SourceKind,
};

use crate::convert::build_frame;
use crate::layout::{Flavor, wheels_field};
use crate::snapshot::testutil::Image;
use crate::tracker::Tracker;

const LENGTH: f64 = 6000.0;
const DT: f64 = 0.1;
/// Two Hypercars and two GT3s; the player drives the second Hypercar.
const LAP: [f64; 4] = [100.0, 101.0, 110.0, 112.0];
const START: [f64; 4] = [40.0, 30.0, 20.0, 10.0];
const CLASS: [&str; 4] = ["Hypercar", "Hypercar", "GT3", "GT3"];
const ID: [i32; 4] = [20, 21, 22, 23];
const ME: usize = 1;
/// Litres a lap.
const BURN: f64 = 3.0;
/// The car ahead of the player stops in the pit lane over this time.
const PIT: (f64, f64) = (200.0, 201.5);
const PIT_CAR: usize = 0;
/// A local yellow in sector 2 over this time.
const YELLOW: (f64, f64) = (150.0, 160.0);

struct Race {
    st: RaceState,
    last: vr_core::Frame,
}

fn race_until(flavor: Flavor, end_s: f64) -> Race {
    let mut img = Image::new(flavor);
    img.info.text("mTrackName", "Circuit de la Sarthe");
    img.info.set("mSession", 10.0);
    img.info.set("mGamePhase", 5.0);
    img.info.set("mLapDist", LENGTH);
    img.info.set("mEndET", 6.0 * 3600.0);
    img.info.set("mMaxLaps", 2_147_483_647.0);
    img.info.set("mInRealtime", 1.0);
    for (i, id) in ID.into_iter().enumerate() {
        img.add(id);
        let s = &mut img.car(i).scoring;
        s.text("mDriverName", &format!("Driver {}", i + 1));
        s.text("mVehicleName", &format!("Team #{}", i + 1));
        s.text("mVehicleClass", CLASS[i]);
        s.set("mLastLapTime", -1.0);
        s.set("mBestLapTime", -1.0);
        s.set("mCountLapFlag", 2.0);
    }
    img.player = Some(ME);
    img.car(ME).telem.set("mFuelCapacity", 90.0);
    let mut st = RaceState::new(
        crate::convert::game(flavor),
        SourceKind::Live,
        Capabilities::ALL,
    );
    let mut t = Tracker::default();
    let mut dist = START;
    let mut laps = [0i32; 4];
    let mut crossed = [0.0f64; 4];
    let mut s1 = [0.0f64; 4];
    let mut s2 = [0.0f64; 4];
    let mut best = [f64::INFINITY; 4];
    let mut now = 0.0;
    let mut frame = None;
    while now <= end_s {
        let pitting = |i: usize| i == PIT_CAR && (PIT.0..PIT.1).contains(&now);
        for i in 0..4 {
            if !pitting(i) {
                dist[i] += LENGTH / LAP[i] * DT;
            }
            let s = &mut img.car(i).scoring;
            let sector_before = (dist[i] - LENGTH / LAP[i] * DT) / LENGTH * 3.0;
            if dist[i] >= LENGTH {
                dist[i] -= LENGTH;
                laps[i] += 1;
                let lap = now - crossed[i];
                crossed[i] = now;
                best[i] = best[i].min(lap);
                s.set("mLastLapTime", lap);
                s.set("mBestLapTime", best[i]);
                s.set("mLastSector1", s1[i]);
                s.set("mLastSector2", s2[i]);
                s.set("mBestSector1", s1[i]);
                s.set("mBestSector2", s2[i]);
            }
            let sector = (dist[i] / LENGTH * 3.0) as i32;
            if sector == 1 && sector_before < 1.0 {
                s1[i] = now - crossed[i];
                s.set("mCurSector1", s1[i]);
            }
            if sector == 2 && sector_before < 2.0 {
                s2[i] = now - crossed[i];
                s.set("mCurSector2", s2[i]);
            }
            // mSector: 1, 2, then 0 for the last.
            s.set("mSector", f64::from((sector + 1) % 3));
            s.set("mLapDist", dist[i]);
            s.set("mTotalLaps", f64::from(laps[i]));
            s.set("mInPits", f64::from(u8::from(pitting(i))));
            s.set("mPitState", if pitting(i) { 3.0 } else { 0.0 });
            s.set(
                "mLocalVel.z",
                if pitting(i) { 0.0 } else { -LENGTH / LAP[i] },
            );
        }
        let progress = |i: usize| f64::from(laps[i]) + dist[i] / LENGTH;
        let leader = (0..4)
            .max_by(|a, b| progress(*a).total_cmp(&progress(*b)))
            .unwrap();
        for i in 0..4 {
            let ahead = (0..4).filter(|j| progress(*j) > progress(i)).count();
            let s = &mut img.car(i).scoring;
            s.set("mPlace", ahead as f64 + 1.0);
            let behind = progress(leader) - progress(i);
            s.set("mLapsBehindLeader", behind.floor());
            s.set("mTimeBehindLeader", behind * LAP[leader]);
        }
        let yellow = (YELLOW.0..YELLOW.1).contains(&now);
        img.info
            .set_all("mSectorFlag", &[0.0, if yellow { 1.0 } else { 0.0 }, 0.0]);
        img.info.set("mCurrentET", now);
        let t_me = &mut img.car(ME).telem;
        t_me.set("mElapsedTime", now);
        t_me.set("mFuel", 60.0 - BURN * progress(ME));
        t_me.set("mLocalVel.z", -LENGTH / LAP[ME]);
        t_me.set(&format!("{}[0].mPressure", wheels_field(flavor)), 180.0);
        let snap = img.snapshot();
        let f = build_frame(&snap.parts().unwrap(), &mut t, 0, (now * 1000.0) as i64);
        st.ingest_at(f.clone(), (now * 1000.0) as i64);
        frame = Some(f);
        now += DT;
    }
    Race {
        st,
        last: frame.unwrap(),
    }
}

fn the_engine_reads(flavor: Flavor) {
    let Race { st, last } = race_until(flavor, 420.0);
    let b = st.brief().unwrap();
    assert_eq!(b.meta.game, crate::convert::game(flavor));
    let me = b.player.unwrap();
    assert_eq!(me.car.driver, "Driver 2");
    assert_eq!(me.car.number, "2");
    assert_eq!((me.car.position, me.car.class_position), (Some(2), Some(2)));
    assert_eq!(me.cars_in_class, 2);
    let lap = me.last_lap_s.unwrap();
    assert!((lap - LAP[ME]).abs() <= DT, "{lap}");

    // The leader of the class runs a second a lap faster.
    let ahead = b.ahead.unwrap();
    assert_eq!(ahead.car.driver, "Driver 1");
    assert_eq!(ahead.mode, GapMode::RaceTime);
    let gap = ahead.gap_s.unwrap();
    let want = last.car(20 + ME).unwrap().gap_to_leader_s.unwrap();
    assert!((gap - want).abs() < 0.2, "{gap} vs {want}");
    let trend = ahead.trend_s_per_lap.unwrap();
    assert!((trend - 1.0).abs() < 0.1, "a second a lap: {trend}");
    assert_eq!(b.behind, None, "last of the class");

    // The GT3s are a class of their own.
    let gt3 = last.car(22).unwrap();
    assert_eq!((gt3.position, gt3.class_position), (Some(3), Some(1)));
    assert_eq!(last.car(23).unwrap().class_position, Some(2));

    let fuel = b.fuel.unwrap();
    assert_eq!(fuel.basis, FuelBasis::History);
    let per_lap = fuel.per_lap_l.unwrap();
    assert!((per_lap - BURN).abs() < 0.01, "{per_lap}");
    let flow = last.player.as_ref().unwrap().fuel_use_lph.unwrap();
    assert!((flow - BURN / LAP[ME] * 3600.0).abs() < 1.0, "{flow}");

    let s = st.sectors(&SectorsParams::default()).unwrap();
    assert_eq!(s.basis, SectorBasis::GameLines);
    for (got, want) in s.starts.iter().zip([0.0, 1.0 / 3.0, 2.0 / 3.0]) {
        assert!((got - want).abs() < 0.001, "{:?}", s.starts);
    }
    let sectors = &last.player_car().unwrap().extra.best_sector_s;
    for (got, want) in sectors.iter().zip([LAP[ME] / 3.0; 3]) {
        assert!((got.unwrap() - want).abs() <= 2.0 * DT, "{sectors:?}");
    }

    let events = st.event_log().last(500);
    let has = |f: &dyn Fn(&EventKind) -> bool| events.iter().any(|e| f(&e.kind));
    assert!(has(&|k| matches!(
        k,
        EventKind::PitEntry { car_idx: 20, .. }
    )));
    assert!(has(&|k| matches!(
        k,
        EventKind::PitExit { car_idx: 20, .. }
    )));
    assert!(has(&|k| matches!(
        k,
        EventKind::FlagRaised { flag: Flag::Yellow }
    )));
    assert!(has(&|k| matches!(
        k,
        EventKind::FlagCleared { flag: Flag::Yellow }
    )));
    assert!(has(&|k| matches!(
        k,
        EventKind::LapCompleted {
            lap: 4,
            position: Some(2),
            ..
        }
    )));
    assert_eq!(last.session.flags, [Flag::Green]);
}

#[test]
fn the_engine_reads_an_lmu_race() {
    the_engine_reads(Flavor::Lmu);
}

#[test]
fn the_engine_reads_an_rf2_race() {
    the_engine_reads(Flavor::Rf2);
}
