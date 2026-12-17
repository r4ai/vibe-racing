//! Laps of the demo race, kept the way `vr serve` keeps them, read back and
//! compared.

use vr_core::Capabilities;
use vr_engine::{RaceState, SessionRecord, SourceKind};
use vr_lab::{compare, lap, library, stats};
use vr_replay::{SynthConfig, synth_frames};
use vr_server::SessionStore;
use vr_server::lake::Writer;

/// Three laps of the demo race kept in `dir`; the session's id.
fn keep(dir: &std::path::Path) -> (SessionStore, String) {
    keep_laps(dir, 3)
}

/// `laps` laps of the demo race kept in `dir`; the session's id.
fn keep_laps(dir: &std::path::Path, laps: i32) -> (SessionStore, String) {
    keep_with(dir, laps, None)
}

/// `laps` laps of the demo race kept in `dir`, the player stopping in the
/// pits on `pit`; the session's id.
fn keep_with(dir: &std::path::Path, laps: i32, pit: Option<i32>) -> (SessionStore, String) {
    let store = SessionStore::new(dir);
    let cfg = SynthConfig {
        laps: laps + 1,
        cars: 2,
        player_pit_lap: pit,
        ..SynthConfig::demo()
    };
    let mut state = RaceState::new("synthetic", SourceKind::Synthetic, Capabilities::ALL);
    let mut lake = Writer::new().unwrap();
    let id = "20260101-000000-race-demo-raceway";
    for (i, f) in synth_frames(cfg, Some(f64::from(laps) * 92.0))
        .into_iter()
        .enumerate()
    {
        lake.push(&f);
        state.ingest(f);
        if i % 3000 == 2999 {
            lake.flush(dir, id).unwrap();
        }
    }
    lake.flush(dir, id).unwrap();
    let mut r = SessionRecord::of(&state).unwrap();
    r.id = id.into();
    store.save(r).unwrap();
    (store, id.into())
}

#[test]
fn demo_laps_are_read_from_the_lake_and_compared_corner_by_corner() {
    let dir = tempfile::tempdir().unwrap();
    let (store, id) = keep(dir.path());
    let laps = lap::laps(&store, &id).unwrap();
    assert!(laps.contains(&2) && laps.contains(&3), "{laps:?}");

    let a = lap::load(&store, &id, 2, &lap::Want::default()).unwrap();
    assert_eq!(a.source, lap::Source::Lake);
    assert!((a.length_m - 4602.0).abs() < 5.0, "{}", a.length_m);
    let t = a.time_s.unwrap();
    assert!((86.0..94.0).contains(&t), "lap time {t}");
    let record = store.find(&id).unwrap();
    let timed = |n: i32| record.laps.iter().find(|l| l.lap == n).unwrap().time_s;
    assert_eq!(a.time_s, timed(2), "the time the game timed for that lap");
    assert_ne!(timed(2), timed(3));
    assert_eq!(*a.time.last().unwrap(), t);
    assert!(*a.distance.last().unwrap() > a.length_m - 20.0);
    assert!(a.distance.windows(2).all(|w| w[1] > w[0]));
    assert!(
        a.channel("rr_load_n").is_some(),
        "every channel of the lake"
    );
    assert_eq!(a.x.len(), a.len(), "the line is worked out");
    let s = stats::stats(a.channel("speed_kmh").unwrap()).unwrap();
    assert!(s.max > 220.0 && s.min < 140.0, "{s:?}");
    let p = stats::pedals(&a).unwrap();
    assert!(p.full_throttle > 0.3 && p.braking > 0.05, "{p:?}");

    let b = lap::load(&store, "last", 3, &lap::Want::only(&["speed_kmh", "gear"])).unwrap();
    assert_eq!(b.channels.len(), 2);
    let o = compare::overlay(&[a.clone(), b.clone()], 5.0);
    let d = compare::delta(&o.laps[0], &o.laps[1]);
    let end = *d.last().unwrap();
    let told = b.time_s.unwrap() - a.time_s.unwrap();
    assert!(
        (end - told).abs() < 0.005,
        "delta at the end {end} vs {told}"
    );

    let record = store.find(&id).unwrap();
    let segs = compare::segments(record.track.as_deref(), a.length_m);
    assert_eq!(segs[1].name, "T1", "{segs:?}");
    let rows = compare::by_segment(&o, &segs, 0);
    let sum: f64 = rows.iter().map(|r| r.laps[1].delta_s).sum();
    assert!((sum - end).abs() < 1e-6, "corners add up: {sum} vs {end}");
    let t1 = rows.iter().find(|r| r.segment.name == "T1").unwrap();
    let apex = t1.laps[0].min_kmh.unwrap();
    assert!((70.0..140.0).contains(&apex), "T1 apex {apex}");
    // A corner begins where the braking for it does: the brake, then the
    // slowest point, then the throttle back, all inside T1.
    let brake = t1.laps[0].brake_m.expect("brakes for T1");
    let throttle = t1.laps[0].throttle_m.expect("throttle out of T1");
    assert!(
        brake >= t1.segment.from_m && brake < t1.segment.from_m + 100.0,
        "{brake}"
    );
    assert!(
        throttle > brake + 50.0 && throttle <= t1.segment.to_m,
        "{throttle}"
    );

    let entries = library::list(&store, &library::Filter::default());
    assert_eq!(entries.len(), 1);
    assert!(entries[0].has_lake && entries[0].bytes > 10_000);
    assert_eq!(entries[0].track.as_deref(), Some("Demo Raceway - GP"));
    let w = store.find(&entries[0].id).unwrap().weather.unwrap();
    assert!(w.air_temp_c.is_some() && w.track_temp_c.is_some(), "{w:?}");
    assert_eq!(
        (entries[0].air_c, entries[0].track_c),
        (w.air_temp_c, w.track_temp_c)
    );
}

#[test]
fn a_track_with_no_corners_written_gets_them_off_its_best_lap() {
    let dir = tempfile::tempdir().unwrap();
    let (store, id) = keep(dir.path());
    // The demo circuit under a name with nothing written for it.
    let mut r = store.find(&id).unwrap();
    r.track = Some("Nowhere Park".into());
    store.save(r.clone()).unwrap();
    let (best, _) = vr_lab::race::best_counted(&r).unwrap();
    // Any lap read: the best is read for the corners and they are kept.
    let other = if best == 2 { 3 } else { 2 };
    let a = lap::load(&store, &id, other, &lap::Want::only(&["speed_kmh"])).unwrap();
    let read = vr_engine::tracks::bends("Nowhere Park", a.length_m).expect("learned");
    // Off the best lap, not the one read.
    let fastest = lap::load(&store, &id, best, &lap::Want::default()).unwrap();
    assert_eq!(read, vr_lab::track::detect(&fastest));
    assert_ne!(read, vr_lab::track::detect(&a), "the laps differ");
    let kept = vr_lab::track::path(dir.path(), "Nowhere Park", a.length_m);
    assert_eq!(
        vr_lab::track::from_lines(&std::fs::read_to_string(kept).unwrap()),
        read
    );
    // On the corners written for the demo circuit: every one read lies on
    // one written, and each written corner braked for is found.
    let written = vr_engine::tracks::bends("Demo Raceway", a.length_m).unwrap();
    assert_eq!(read.len(), written.len(), "{read:?}");
    for b in read {
        assert!(
            written.iter().any(|w| b.from < w.to && w.from < b.to),
            "{b:?} on none of {written:?}"
        );
    }
    let t1 = read[0];
    assert_eq!(t1.name, "T1");
    assert!((t1.from - 0.185).abs() < 0.01, "{t1:?}");
    assert!((t1.to - 0.234).abs() < 0.01, "{t1:?}");
    // The analysis cuts the lap at them, named.
    let segs = compare::segments(Some("Nowhere Park"), a.length_m);
    assert!(segs.iter().any(|s| s.name == "T1"), "{segs:?}");
    assert!(segs.iter().any(|s| s.name == "T1 手前"), "{segs:?}");
}

#[test]
fn the_best_lap_read_without_the_yaw_is_read_again_for_the_corners() {
    let dir = tempfile::tempdir().unwrap();
    let (store, id) = keep(dir.path());
    let mut r = store.find(&id).unwrap();
    r.track = Some("Bare Park".into());
    store.save(r.clone()).unwrap();
    let (best, _) = vr_lab::race::best_counted(&r).unwrap();
    let a = lap::load(&store, &id, best, &lap::Want::only(&["speed_kmh"])).unwrap();
    let read = vr_engine::tracks::bends("Bare Park", a.length_m).expect("learned");
    let full = lap::load(&store, &id, best, &lap::Want::default()).unwrap();
    assert_eq!(read, vr_lab::track::detect(&full));
}

#[test]
fn the_engine_names_the_turns_where_the_demo_circuit_has_them() {
    let c = vr_replay::circuit::Circuit::demo();
    let named = vr_engine::tracks::bends("Demo Raceway", c.length_m).expect("known");
    let have: Vec<String> = c
        .bends
        .iter()
        .map(|b| format!("{} {:.3} {:.3}", b.name, b.from, b.to))
        .collect();
    assert_eq!(named.len(), c.bends.len(), "{have:?}");
    let mut before = 0.0_f64;
    for (n, b) in named.iter().zip(&c.bends) {
        assert_eq!(n.name, b.name);
        let from = b.from.max(before);
        before = b.to;
        assert!(
            (n.from - from).abs() < 0.002 && (n.to - b.to).abs() < 0.002,
            "{} named {:.3}-{:.3}; circuit {have:?}",
            n.name,
            n.from,
            n.to
        );
    }
}

#[test]
fn the_run_sheet_adds_the_sectors_up_to_each_lap() {
    let dir = tempfile::tempdir().unwrap();
    let (store, id) = keep(dir.path());
    let s = vr_lab::sheet::sheet(&store, &id).unwrap();
    // The weather the run ended in, for telling runs apart.
    let w = store.find(&id).unwrap().weather.unwrap();
    assert!(s.air_c.is_some() && s.track_c.is_some(), "{w:?}");
    assert_eq!((s.air_c, s.track_c), (w.air_temp_c, w.track_temp_c));
    let timed: Vec<&vr_lab::SheetRow> = s
        .rows
        .iter()
        .filter(|r| r.time_s.is_some() && r.sectors.iter().all(Option::is_some))
        .collect();
    assert!(timed.len() >= 2, "{:?}", s.rows);
    for r in &timed {
        let sum: f64 = r.sectors.iter().flatten().sum();
        assert!(
            (sum - r.time_s.unwrap()).abs() < 0.005,
            "lap {}: {sum} against {:?}",
            r.lap,
            r.time_s
        );
        assert!(r.top_kmh.unwrap() > 220.0, "{r:?}");
        assert!(
            r.tyres_c.is_some_and(|t| t.iter().all(|c| *c > 50.0)),
            "{r:?}"
        );
        assert!(r.full_throttle.unwrap() > 0.3, "{r:?}");
    }
    let (best, ideal) = (s.best_s.unwrap(), s.ideal_s.unwrap());
    assert!(ideal <= best + 1e-9 && ideal > best - 2.0, "{ideal} {best}");
    // Finer stretches find at least as much as the sectors.
    let corners = s.ideal_by_corner_s.unwrap();
    assert!(
        corners <= ideal + 0.005 && corners > best - 2.0,
        "{corners} {ideal}"
    );
    assert!(s.rows[0].first && !s.rows[1].first);
    // The demo's track is named: a column a corner, the lap cut at each
    // exit, every timed lap's corners adding up to its time.
    assert_eq!(s.corner_names.len(), 10);
    assert_eq!(s.corner_starts.len(), 10);
    for r in &timed {
        let sum: f64 = r.corners.iter().flatten().sum();
        assert!(
            (sum - r.time_s.unwrap()).abs() < 0.005,
            "lap {}: {sum}",
            r.lap
        );
    }
    assert!(s.best_corners.iter().all(Option::is_some));
    // Each corner alone is no longer than its stretch from the exit
    // before, the same where it begins at that exit (T4 after T3).
    assert_eq!(s.bend_spans.len(), 10);
    for r in &timed {
        assert_eq!(r.bends.len(), 10, "lap {}", r.lap);
        for (b, c) in r.bends.iter().zip(&r.corners) {
            assert!(b.unwrap() <= c.unwrap() + 1e-9, "lap {}", r.lap);
        }
        assert!(
            r.bends[0].unwrap() < r.corners[0].unwrap() - 1.0,
            "T1 has a straight"
        );
        assert!((r.bends[3].unwrap() - r.corners[3].unwrap()).abs() < 1e-9);
    }
    // A column of the report: over the lap it reads as the sheet does;
    // over T1 the slowest speed is no lower than the lap's.
    let col =
        |c: &str| vr_lab::report::column(&store, &s, &vr_lab::report::Column::parse(c).unwrap());
    let top = col("speed_kmh:max").unwrap();
    let slowest = col("speed_kmh:min@T1").unwrap();
    assert_eq!(top.unit, "km/h");
    assert_eq!(top.laps.len(), s.rows.len());
    for ((r, (l, t)), (_, m)) in s.rows.iter().zip(&top.laps).zip(&slowest.laps) {
        assert_eq!((r.lap, *t), (*l, r.top_kmh));
        assert!(m.unwrap() >= r.min_kmh.unwrap(), "lap {l}");
    }
    assert!(col("speed_kmh:min@T99").is_err());
    let math = vr_lab::math::definitions(&["mps = speed_kmh / 3.6".into()]).unwrap();
    let mut l = lap::load(&store, &id, timed[0].lap, &lap::Want::only(&["speed_kmh"])).unwrap();
    vr_lab::math::apply(&mut l, &math).unwrap();
    let top = stats::stats(l.channel("mps").unwrap()).unwrap().max;
    assert!((top * 3.6 - timed[0].top_kmh.unwrap()).abs() < 1e-9);
    // The demo tells its sector lines, as the games that do.
    let told = store.find(&id).unwrap().sectors;
    assert!(told.len() >= 2, "{told:?}");
    assert!(s.game_sectors);
    assert_eq!(s.sector_starts, told);

    // Where the game tells its sector lines, the sheet cuts there.
    let mut r = store.find(&id).unwrap();
    r.sectors = vec![0.0, 0.25];
    store.save(r).unwrap();
    let g = vr_lab::sheet::sheet(&store, &id).unwrap();
    assert!(g.game_sectors);
    assert_eq!(g.sector_starts, [0.0, 0.25]);
    assert_eq!(g.best_sectors.len(), 2);
    let row = g.rows.iter().find(|r| r.lap == timed[0].lap).unwrap();
    let sum: f64 = row.sectors.iter().flatten().sum();
    assert!((sum - row.time_s.unwrap()).abs() < 0.005, "{row:?}");
}

#[test]
fn a_lap_in_the_lake_is_read_from_there_a_lap_only_traced_from_its_trace() {
    let dir = tempfile::tempdir().unwrap();
    let (store, id) = keep(dir.path());
    let lake = lap::kept(&store, &id).unwrap();
    assert!(!lake.is_empty());
    assert!(
        lake.iter().all(|&(_, s)| s == lap::Source::Lake),
        "{lake:?}"
    );
    let first = lake[0].0;
    for n in [first, 9] {
        let t = vr_engine::LapTrace {
            lap: n,
            time_s: 90.0,
            ..Default::default()
        };
        store.save_trace(&id, &t).unwrap();
    }
    let mut want = lake.clone();
    want.push((9, lap::Source::Trace));
    assert_eq!(lap::kept(&store, &id).unwrap(), want);
}

#[test]
fn a_session_is_written_for_motec_with_a_beacon_a_finished_lap() {
    let dir = tempfile::tempdir().unwrap();
    let (store, id) = keep(dir.path());
    let log = vr_lab::ld::session(&store, &id, 10).unwrap();
    let record = store.find(&id).unwrap();
    let finished: Vec<i32> = record
        .laps
        .iter()
        .filter(|l| l.time_s.is_some())
        .map(|l| l.lap)
        .collect();
    let beacons: Vec<i32> = log.laps.iter().map(|(n, _)| *n).collect();
    assert!(!beacons.is_empty());
    assert!(beacons.iter().all(|n| finished.contains(n)), "{beacons:?}");
    // The lap the session ended in still has its samples, past the last
    // beacon.
    let samples = log.channels[0].values.len() as f64 / 10.0;
    let last = log.laps.last().unwrap().1;
    assert!(samples > last + 1.0, "{samples} {last}");
    assert_eq!(log.head.venue, record.track.clone().unwrap_or_default());
}

#[test]
fn a_corner_is_read_over_every_counted_lap() {
    let dir = tempfile::tempdir().unwrap();
    let (store, id) = keep_laps(dir.path(), 5);
    let s = vr_lab::sheet::sheet(&store, &id).unwrap();
    let counted: Vec<&vr_lab::SheetRow> = s.rows.iter().filter(|r| r.clean).collect();
    assert!(counted.len() >= 2, "{:?}", s.rows);
    let name = s.corner_names[0].clone();
    let c = vr_lab::report::corner_spread(&store, &s, &name).unwrap();
    assert_eq!((c.corner.as_str(), c.laps), (name.as_str(), counted.len()));
    // The fastest lap through it is the one with the corner's best time.
    let best = counted
        .iter()
        .filter_map(|r| Some((r.lap, r.corners[0]?)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap();
    assert_eq!(c.best_lap, Some(best.0));
    assert_eq!(c.time_s.unwrap().best, Some(best.1));
    // The demo car laps alike: the brake on within a few metres, the
    // throttle back on after it, the slowest speed a corner's.
    let brake = c.brake_on_m.unwrap();
    let pickup = c.pickup_m.unwrap();
    assert!(brake.sd < 5.0, "{brake:?}");
    assert!(pickup.mean > brake.mean, "{pickup:?} {brake:?}");
    assert!(c.min_kmh.unwrap().mean > 50.0, "{c:?}");
    assert!(vr_lab::report::corner_spread(&store, &s, "nowhere").is_err());
    // Every corner at once, a name the sheet lacks left out.
    let all = vr_lab::report::spreads(&store, &s, &[name.as_str(), "nowhere", &s.corner_names[1]]);
    assert_eq!(all.len(), 2);
    assert_eq!(all[0], c);
    assert_eq!(all[1].corner, s.corner_names[1]);
    assert_eq!(all[1].time_s.unwrap().mean, {
        let t: Vec<f64> = counted.iter().filter_map(|r| r.corners[1]).collect();
        t.iter().sum::<f64>() / t.len() as f64
    });
}

#[test]
fn corners_kept_for_a_track_are_changed_and_read_again_off_a_lap() {
    use vr_lab::track::{self, Edit, ReadOff};
    let dir = tempfile::tempdir().unwrap();
    let (store, id) = keep(dir.path());
    const T: &str = "Edit Park";
    let mut r = store.find(&id).unwrap();
    r.track = Some(T.into());
    store.save(r.clone()).unwrap();
    let (best, _) = vr_lab::race::best_counted(&r).unwrap();
    let other = if best == 2 { 3 } else { 2 };
    let full = |n: i32| lap::load(&store, &id, n, &lap::Want::default()).unwrap();
    let fastest = full(best);
    let len = fastest.length_m;
    let read_off = |lap: i32| {
        Some(ReadOff {
            session: id.clone(),
            lap,
        })
    };
    // Read off the best lap the first time a lap is loaded.
    assert_eq!(track::kept_from(&store, T, len), read_off(best));
    let file = store.corners_file(T, len).unwrap();
    let kept = || track::from_lines(&std::fs::read_to_string(&file).unwrap());
    // Named: kept, taught, still read off the best lap.
    let named =
        track::change(&store, T, len, &[Edit::Name("T1".into(), "Paddock".into())]).unwrap();
    assert_eq!(named[0].name, "Paddock");
    assert_eq!(named.len(), track::detect(&fastest).len());
    assert_eq!(kept(), named);
    assert_eq!(vr_engine::tracks::bends(T, len), Some(&named[..]));
    assert_eq!(track::kept_from(&store, T, len), read_off(best));
    // Read again off another lap: its corners, numbered again, in place.
    let again = track::again(&store, &r, Some(other)).unwrap();
    assert_eq!(again, track::detect(&full(other)));
    assert_eq!(again[0].name, "T1");
    assert_eq!(kept(), again);
    assert_eq!(vr_engine::tracks::bends(T, len), Some(&again[..]));
    assert_eq!(track::kept_from(&store, T, len), read_off(other));
    // Kept under a length a few metres off: that file goes, the lap's
    // length is written; no lap given reads the best.
    let off = track::path(dir.path(), T, len + 10.0);
    std::fs::rename(&file, &off).unwrap();
    let best_again = track::again(&store, &r, None).unwrap();
    assert_eq!(best_again, track::detect(&fastest));
    assert!(!off.exists());
    assert_eq!(store.corners_file(T, len), Some(file.clone()));
    assert_eq!(track::kept_from(&store, T, len), read_off(best));
    // The corners written in the program are not changed here.
    let mut demo = r.clone();
    demo.track = Some("Demo Raceway - GP".into());
    for e in [
        track::change(&store, "Demo Raceway - GP", len, &[]).unwrap_err(),
        track::again(&store, &demo, None).unwrap_err(),
    ] {
        assert!(e.contains("written in the program"), "{e}");
    }
    assert_eq!(track::kept_from(&store, "Demo Raceway - GP", len), None);
}

#[test]
fn a_stop_on_the_sheet_says_what_it_cost() {
    let dir = tempfile::tempdir().unwrap();
    let (store, id) = keep_with(dir.path(), 6, Some(3));
    let s = vr_lab::sheet::sheet(&store, &id).unwrap();
    assert_eq!(s.stops.len(), 1, "{:?}", s.stops);
    let stop = &s.stops[0];
    // Lap 2 had an incident: the stint before counts none, so the stint
    // after sets the pace.
    let lost = stop.lost_s.expect("in and out laps timed");
    assert_eq!(Some(lost), vr_lab::pace::stop_lost_s(&s.rows, stop));
    // The lane and the box take far more than a lap's spread.
    assert!(lost > 10.0, "{stop:?}");
}
