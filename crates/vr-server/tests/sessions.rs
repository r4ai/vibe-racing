//! Kept sessions, and a collector that survives a game that goes quiet.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use tokio::sync::broadcast;
use vr_core::*;
use vr_engine::*;
use vr_replay::{SynthConfig, SynthSource, synth_frames};
use vr_server::*;

fn record(id: &str, started_ms: i64) -> SessionRecord {
    let mut st = RaceState::new("synthetic", SourceKind::Replay, Capabilities::ALL);
    let cfg = SynthConfig {
        laps: 3,
        cars: 3,
        ..Default::default()
    };
    for f in synth_frames(cfg, Some(200.0)) {
        st.ingest(f);
    }
    let mut r = SessionRecord::of(&st).unwrap();
    r.id = id.into();
    r.started_ms = started_ms;
    r
}

#[test]
fn sessions_are_listed_found_noted_and_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("sessions"));
    assert!(store.list().is_empty());
    assert_eq!(store.find("last"), Err(FindError::None("last".into())));
    for (id, at) in [
        ("20260101-000000-race-a", 1_000_000),
        ("20260102-000000-race-b", 3_000_000),
        ("20260102-120000-race-b", 2_000_000),
    ] {
        assert_eq!(store.save(record(id, at)).unwrap(), id);
    }
    // Not a session, or damaged: left out.
    std::fs::write(store.dir().join("x.txt"), "no").unwrap();
    std::fs::write(store.dir().join("bad.json"), "{").unwrap();
    let ids: Vec<String> = store.list().into_iter().map(|r| r.id).collect();
    assert_eq!(
        ids,
        [
            "20260102-000000-race-b",
            "20260102-120000-race-b",
            "20260101-000000-race-a"
        ]
    );
    let find = |k: &str| store.find(k).map(|r| r.id);
    assert_eq!(find("last").unwrap(), "20260102-000000-race-b");
    assert_eq!(find("1").unwrap(), "20260102-000000-race-b");
    assert_eq!(find("3").unwrap(), "20260101-000000-race-a");
    assert_eq!(find("4"), Err(FindError::None("4".into())));
    assert_eq!(find("0"), Err(FindError::None("0".into())));
    assert_eq!(find("20260101").unwrap(), "20260101-000000-race-a");
    assert!(matches!(find("20260102"), Err(FindError::Several(..))));
    assert_eq!(find("2027"), Err(FindError::None("2027".into())));

    assert_eq!(
        store.note("3", "  good tyres ").unwrap().note.as_deref(),
        Some("good tyres")
    );
    assert!(
        store
            .find("3")
            .unwrap()
            .line()
            .ends_with("| note: good tyres")
    );
    assert_eq!(store.note("3", " ").unwrap().note, None);

    store.delete("20260101-000000-race-a").unwrap();
    assert_eq!(store.list().len(), 2);
    assert!(store.delete("20260101").is_err());
}

#[test]
fn ids_cannot_leave_the_directory() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("sessions"));
    store.save(record("../../evil", 1)).unwrap();
    assert!(store.dir().join("evil.json.zst").exists());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn only_session_files_are_read_as_sessions() {
    use std::path::Path;
    assert!(is_session_file(Path::new("a/20261210-race.json.zst")));
    assert!(is_session_file(Path::new("20261210-race.json")));
    assert!(!is_session_file(Path::new("math.txt")));
    assert!(!is_session_file(Path::new("20261210-race.json.zst.tmp")));
    assert!(!is_session_file(Path::new("lake")));
}

#[test]
fn saving_again_joins_the_same_session() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path());
    let first = record("20260101-000000-race-a", 1_000_000);
    store.save(first.clone()).unwrap();
    store.note("last", "mine").unwrap();
    // The collector was restarted: another id, nearly the same start.
    let mut again = record("20260101-000005-race-a", 1_005_000);
    again.laps.retain(|l| l.lap > 1);
    assert_eq!(store.save(again).unwrap(), first.id);
    let all = store.list();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].note.as_deref(), Some("mine"));
    assert_eq!(all[0].laps, first.laps);
    // A different one is kept apart.
    let other = record("20260101-010000-race-a", 4_600_000);
    store.save(other).unwrap();
    assert_eq!(store.list().len(), 2);
}

fn state() -> SharedState {
    Arc::new(RwLock::new(RaceState::new(
        "synthetic",
        SourceKind::Live,
        Capabilities::ALL,
    )))
}

/// Plays a race, but goes quiet after a few frames when opened first.
struct Quiet {
    inner: SynthSource,
    frames_left: usize,
}

impl TelemetrySource for Quiet {
    fn game(&self) -> &str {
        "quiet"
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities::ALL
    }
    fn poll(&mut self, _timeout: Duration) -> Result<Poll, SourceError> {
        if self.frames_left == 0 {
            std::thread::sleep(Duration::from_millis(5));
            return Ok(Poll::Idle);
        }
        self.frames_left -= 1;
        self.inner.poll(Duration::ZERO)
    }
    fn extras(&mut self) -> Option<Extras> {
        self.inner.extras()
    }
}

#[test]
fn a_live_game_that_goes_quiet_is_opened_again() {
    let opened = Arc::new(AtomicUsize::new(0));
    let count = opened.clone();
    let factory: SourceFactory = Box::new(move || {
        let first = count.fetch_add(1, Ordering::SeqCst) == 0;
        Ok(Box::new(Quiet {
            inner: SynthSource::new(SynthConfig::default(), 0.0),
            frames_left: if first { 5 } else { 100 },
        }) as Box<dyn TelemetrySource>)
    });
    let st = state();
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, _rx) = broadcast::channel(64);
    let cfg = CollectorConfig {
        stall: Duration::from_millis(60),
        retry_delay: Duration::from_millis(1),
        ..Default::default()
    };
    let t = Instant::now();
    let h = spawn_collector(factory, st.clone(), tx, cfg, stop.clone()).unwrap();
    while st.read().unwrap().frames_ingested() < 105 {
        assert!(t.elapsed() < Duration::from_secs(10), "never reopened");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(t.elapsed() >= Duration::from_millis(60));
    // Quiet again: the driver is told that the data is old.
    while st.read().unwrap().meta().connected {
        assert!(t.elapsed() < Duration::from_secs(10), "still connected");
        std::thread::sleep(Duration::from_millis(1));
    }
    stop.store(true, Ordering::Relaxed);
    h.join().unwrap();
}

#[test]
fn the_collector_keeps_sessions_and_extras() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path());
    let st = state();
    let (tx, _rx) = broadcast::channel(10_000);
    let cfg = CollectorConfig {
        sessions: Some(store.clone()),
        ..Default::default()
    };
    let factory: SourceFactory = Box::new(|| {
        Ok(Box::new(SynthSource::new(
            SynthConfig {
                laps: 3,
                ..Default::default()
            },
            0.0,
        )) as Box<dyn TelemetrySource>)
    });
    spawn_collector(
        factory,
        st.clone(),
        tx,
        cfg,
        Arc::new(AtomicBool::new(false)),
    )
    .unwrap()
    .join()
    .unwrap();
    let all = store.list();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].laps_completed, 3);
    assert_eq!(all[0].others.len(), 11);
    assert_eq!(
        all[0].setup.as_ref().unwrap().name.as_deref(),
        Some("baseline")
    );
    assert_eq!(st.channels(&ChannelsParams::default()).unwrap().total, 1);
}

#[test]
fn finite_sources_are_read_into_sessions() {
    let mut src = SynthSource::new(
        SynthConfig {
            laps: 2,
            ..Default::default()
        },
        0.0,
    );
    let mut st = RaceState::new("synthetic", SourceKind::Replay, Capabilities::ALL);
    let got = read_sessions(&mut src, &mut st).unwrap();
    assert_eq!(got.len(), 1);
    let (r, laps) = &got[0];
    assert_eq!(r.laps_completed, 2);
    assert!(r.setup.is_some());
    // The first lap starts on the grid, ahead of the line.
    assert_eq!(laps.len(), 2);
    assert_eq!((laps[0].lap, laps[1].lap), (1, 2));
    for (lap, kept) in laps.iter().zip(&r.laps) {
        assert_eq!(lap.speed.len(), vr_engine::TRACE_POINTS);
        assert!((lap.time_s - kept.time_s.unwrap()).abs() < 0.2, "{lap:?}");
    }
}

#[test]
fn laps_are_kept_next_to_their_session() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path());
    let mut src = SynthSource::new(
        SynthConfig {
            laps: 2,
            ..Default::default()
        },
        0.0,
    );
    // A file that is not a MoTeC log keeps nothing.
    let bad = dir.path().join("x.ld");
    std::fs::write(&bad, b"not a log").unwrap();
    assert!(import_motec(&store, &bad, 60.0).is_err());
    assert!(import_motec(&store, &dir.path().join("none.ld"), 60.0).is_err());
    assert!(store.list().is_empty());
    std::fs::remove_file(bad).unwrap();
    // A recorded file comes in with its laps.
    let ids = import_from(&store, &mut src).unwrap();
    assert_eq!(ids.len(), 1);
    let id = ids[0].clone();
    assert_eq!(store.list()[0].id, id);
    assert_eq!(store.list()[0].game, "synthetic");
    // Every frame too, in its lake, as a session driven.
    assert!(lake::folder(dir.path(), &id).join("telemetry").is_dir());
    let laps: Vec<LapTrace> = (1..=2).map(|l| store.trace(&id, l).unwrap()).collect();
    // Again, with another time: it replaces the first.
    let again = LapTrace {
        time_s: 91.2345,
        pit: true,
        ..laps[0].clone()
    };
    store.save_trace(&id, &again).unwrap();
    let lines = store.traces(&id);
    assert_eq!(lines.len(), 2);
    assert_eq!(
        lines[0],
        TraceLine {
            lap: 1,
            time_s: 91.235,
            pit: true
        }
    );
    assert_eq!(store.trace(&id, 1), Some(again));
    assert_eq!(store.trace(&id, 3), None);
    // The sessions are still listed, and a deleted one takes its laps along.
    assert_eq!(store.list().len(), 1);
    store.delete(&id).unwrap();
    assert!(store.traces(&id).is_empty());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn files_kept_plain_before_are_read_and_compressed() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path());
    let r = record("20260101-000000-race-a", 1_000_000);
    let id = r.id.clone();
    // As the first versions kept them: plain JSON.
    std::fs::write(
        dir.path().join(format!("{id}.json")),
        serde_json::to_vec(&r).unwrap(),
    )
    .unwrap();
    let laps = dir.path().join(format!("{id}.laps"));
    std::fs::create_dir_all(&laps).unwrap();
    let mut t = LapTrace {
        lap: 2,
        time_s: 90.5,
        pit: false,
        length_m: 4000.0,
        ..Default::default()
    };
    t.speed = vec![1000, 1200];
    std::fs::write(
        laps.join("002_90500ms.json"),
        serde_json::to_vec(&t).unwrap(),
    )
    .unwrap();
    assert_eq!(store.find("last").unwrap().id, id);
    assert_eq!(store.trace(&id, 2), Some(t.clone()));
    // Compressed: the same, in smaller files.
    assert_eq!(store.compress().unwrap(), 2);
    assert!(!dir.path().join(format!("{id}.json")).exists());
    let packed = dir.path().join(format!("{id}.json.zst"));
    assert!(packed.exists());
    assert!(
        std::fs::read(&packed)
            .unwrap()
            .starts_with(&[0x28, 0xb5, 0x2f, 0xfd]),
        "zstd"
    );
    assert!(!laps.join("002_90500ms.json").exists());
    assert!(laps.join("002_90500ms.json.zst").exists());
    assert_eq!(store.find("last").unwrap(), r);
    assert_eq!(store.trace(&id, 2), Some(t));
    assert_eq!(store.compress().unwrap(), 0, "nothing left");
    // A deleted session takes its lake along.
    let lake = vr_server::lake::folder(dir.path(), &id).join("telemetry");
    std::fs::create_dir_all(&lake).unwrap();
    std::fs::write(lake.join("run-1.parquet"), b"x").unwrap();
    store.delete(&id).unwrap();
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn the_pit_loss_is_that_of_the_track() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path());
    assert_eq!(store.pit_loss("Spa", "GT3"), None);
    let race = |id: &str, started: i64, track: &str, car: &str, in_lap: f64| {
        let mut r = record(id, started);
        (r.track, r.car) = (Some(track.into()), Some(car.into()));
        r.others.clear();
        let lap = r.laps[0].clone();
        r.laps = (1..=12)
            .map(|n| LapRecord {
                lap: n,
                time_s: Some(if n == 6 { in_lap } else { 90.0 }),
                pit: n == 6 || n == 7,
                caution: false,
                ..lap.clone()
            })
            .collect();
        store.save(r).unwrap();
    };
    race("20260101-000000-race-a", 1_000_000, "Spa", "GT3", 110.0);
    race("20260102-000000-race-a", 2_000_000, "Spa", "GT3", 112.0);
    race("20260103-000000-race-a", 3_000_000, "Spa", "SF23", 115.0);
    race("20260104-000000-race-a", 4_000_000, "Monza", "GT3", 120.0);
    assert_eq!(store.pit_loss("Spa", "GT3"), Some(22.0));
    assert_eq!(store.pit_loss("Spa", "SF23"), Some(25.0));
    // Another car is better than nothing.
    assert_eq!(store.pit_loss("Spa", "MX-5"), Some(25.0));
    assert_eq!(store.pit_loss("Suzuka", "GT3"), None);
}

#[test]
fn tags_are_kept_clean_and_survive_a_later_save() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("sessions"));
    let id = "20260101-000000-race-a";
    store.save(record(id, 1_000_000)).unwrap();
    let r = store
        .tag(id, &[" New-Setup ", "wet", "", "wet"], &[])
        .unwrap();
    assert_eq!(r.tags, ["new-setup", "wet"]);
    let r = store.tag("last", &["quali"], &["WET"]).unwrap();
    assert_eq!(r.tags, ["new-setup", "quali"]);
    // The collector saves the same session again without tags.
    store.save(record(id, 1_000_000)).unwrap();
    assert_eq!(store.find(id).unwrap().tags, ["new-setup", "quali"]);
    let json = serde_json::to_value(store.find(id).unwrap()).unwrap();
    assert_eq!(json["tags"], serde_json::json!(["new-setup", "quali"]));
    let none = store.tag(id, &[], &["new-setup", "quali"]).unwrap();
    assert!(serde_json::to_value(none).unwrap().get("tags").is_none());
}

#[test]
fn corners_are_found_for_the_same_track_within_twenty_metres() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path());
    let tracks = store.tracks_dir();
    std::fs::create_dir_all(&tracks).unwrap();
    let keep = |name: &str| std::fs::write(tracks.join(name), "T1\t0.1\t0.2\n").unwrap();
    // Another track of the same length is not this one.
    keep("other-park-1000.tsv");
    assert_eq!(store.corners_file("Edit Park", 1000.0), None);
    // Exactly the margin off is another layout; far longer, too.
    keep("edit-park-1020.tsv");
    keep("edit-park-5000.tsv");
    assert_eq!(store.corners_file("Edit Park", 1000.0), None);
    keep("edit-park-1010.tsv");
    assert_eq!(
        store.corners_file("Edit Park", 1000.0),
        Some(tracks.join("edit-park-1010.tsv"))
    );
}
