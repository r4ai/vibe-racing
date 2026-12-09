//! A race driven through the pages and the broadcast and into the analysis,
//! to show that what the adapter makes up (clock, gaps, sectors, fuel flow,
//! pit road) is what the engine needs.

use std::f64::consts::TAU;
use std::net::UdpSocket;
use std::time::Duration;

use vr_core::layout::Writer;
use vr_core::shm::MemoryImage;
use vr_core::{Capabilities, Poll, TelemetrySource};
use vr_engine::{
    EventKind, FuelBasis, GapMode, LapsParams, RaceApi, RaceState, SectorBasis, SectorsParams,
    SourceKind, StandingsParams,
};

use crate::broadcast::testutil::{entry, lap, session};
use crate::broadcast::{self, Client, Config, Inbound, State, TrackData};
use crate::convert::testutil::pages;
use crate::convert::{Snapshot, build_frame};
use crate::source::AccSource;
use crate::tracker::Tracker;

const LENGTH: f64 = 4000.0;
const DT: f64 = 0.05;
/// The cars' ids and lap times; the player drives the second.
const IDS: [u16; 3] = [1, 5, 9];
const LAP: [f64; 3] = [81.0, 84.0, 87.0];
const START: [f64; 3] = [30.0, 15.0, 0.0];
const ME: usize = 1;
/// The third car drives through the pit lane in this stretch of time.
const PIT: (f64, f64) = (250.0, 260.0);
const T0_MS: i64 = 1_700_000_000_000;

fn feed(st: &mut State, msg: Inbound, now_ms: i64) {
    // Over the wire and back, as the game would send it.
    st.apply(Inbound::parse(&msg.encode()).unwrap(), now_ms);
}

fn race_until(end_s: f64) -> RaceState {
    let (mut p, mut g, s) = pages();
    g.set("activeCars", 3.0)
        .set_all("carID", &IDS.map(f64::from))
        .set("playerCarID", f64::from(IDS[ME]))
        .set("sessionTimeLeft", 3_600_000.0)
        .set("iBestTime", 0.0)
        .set("iLastTime", 0.0)
        .set("missingMandatoryPits", 255.0);
    let mut st = State::default();
    feed(
        &mut st,
        Inbound::Registration {
            connection_id: 3,
            success: true,
            readonly: false,
            error: String::new(),
        },
        T0_MS,
    );
    feed(
        &mut st,
        Inbound::Track(TrackData {
            name: "Monza".into(),
            meters: LENGTH as i32,
            ..TrackData::default()
        }),
        T0_MS,
    );
    for (id, (n, first, last)) in IDS.into_iter().zip([
        (7, "Grace", "Hopper"),
        (46, "Ada", "Lovelace"),
        (22, "Alan", "Turing"),
    ]) {
        feed(
            &mut st,
            Inbound::Entry(entry(id, n, first, last, 30)),
            T0_MS,
        );
    }
    let mut race = RaceState::new("acc", SourceKind::Live, Capabilities::ALL);
    let mut t = Tracker::default();
    let mut dist = START;
    let mut laps = [0u16; 3];
    let mut crossed = [0.0f64; 3];
    let mut last_ms: [Option<i32>; 3] = [None; 3];
    let mut now = 0.0;
    while now <= end_s {
        let now_ms = T0_MS + (now * 1000.0).round() as i64;
        for i in 0..3 {
            dist[i] += LENGTH / LAP[i] * DT;
            if dist[i] >= LENGTH {
                dist[i] -= LENGTH;
                laps[i] += 1;
                // The game's own lap time, not the steps of this loop.
                last_ms[i] = Some(if laps[i] == 1 {
                    ((now - crossed[i]) * 1000.0).round() as i32
                } else {
                    (LAP[i] * 1000.0) as i32
                });
                crossed[i] = now;
            }
        }
        let progress = |i: usize| f64::from(laps[i]) + dist[i] / LENGTH;
        let position = |i: usize| (0..3).filter(|j| progress(*j) > progress(i)).count() as u16 + 1;

        let mut rt = session(10, 5);
        rt.session_time_ms = (now * 1000.0) as f32;
        rt.session_end_time_ms = (3_600_000.0 - now * 1000.0) as f32;
        feed(&mut st, Inbound::Realtime(rt), now_ms);
        for i in 0..3 {
            let mut c = broadcast::testutil::car(IDS[i], position(i), laps[i], 0.0);
            c.spline = (dist[i] / LENGTH) as f32;
            c.kmh = (LENGTH / LAP[i] * 3.6).round() as u16;
            if i == 2 && (PIT.0..PIT.1).contains(&now) {
                c.location = 2;
            }
            // Full laps split in thirds.
            let split = (LAP[i] * 1000.0 / 3.0) as i32;
            c.last = match last_ms[i] {
                Some(ms) if laps[i] > 1 => lap(IDS[i], Some(ms), &[split; 3]),
                Some(ms) => lap(IDS[i], Some(ms), &[]),
                None => lap(IDS[i], None, &[]),
            };
            feed(&mut st, Inbound::Car(c), now_ms);
        }

        // The player's pages.
        let pct = dist[ME] / LENGTH;
        for (i, d) in dist.iter().enumerate() {
            let a = TAU * d / LENGTH;
            let r = LENGTH / TAU;
            g.set(&format!("carCoordinates[{}]", 3 * i), r * a.cos())
                .set(&format!("carCoordinates[{}]", 3 * i + 2), r * a.sin());
        }
        g.set("packetId", now * 20.0)
            .set("completedLaps", f64::from(laps[ME]))
            .set("normalizedCarPosition", pct)
            .set("currentSectorIndex", (pct * 3.0).floor())
            .set("position", f64::from(position(ME)))
            .set("iCurrentTime", (now - crossed[ME]) * 1000.0)
            .set("sessionTimeLeft", 3_600_000.0 - now * 1000.0);
        if let Some(ms) = last_ms[ME] {
            g.set("iLastTime", f64::from(ms));
        }
        p.set("fuel", 60.0 - 2.5 * progress(ME))
            .set("speedKmh", LENGTH / LAP[ME] * 3.6);
        let snap = Snapshot {
            physics: p.bytes.clone(),
            graphics: g.bytes.clone(),
            statics: s.bytes.clone(),
        };
        let frame = build_frame(&snap, Some(&st), &mut t, 0, now_ms);
        race.ingest_at(frame, now_ms);
        now += DT;
    }
    race
}

/// When car `i` crosses the line the `k`th time.
fn crossing(i: usize, k: f64) -> f64 {
    (k * LENGTH - START[i]) / LENGTH * LAP[i]
}

#[test]
fn the_engine_reads_an_acc_race() {
    let race = race_until(400.0);
    let b = race.brief().unwrap();
    assert_eq!(b.meta.game, "acc");
    let me = b.player.unwrap();
    assert_eq!(me.car.driver, "Ada Lovelace");
    assert_eq!(me.car.position, Some(2));
    assert_eq!(me.last_lap_s, Some(84.0));

    // The gap at the line on the player's 4th lap, and how it grows.
    let ahead = b.ahead.unwrap();
    assert_eq!(ahead.car.driver, "Grace Hopper");
    assert_eq!((ahead.mode, ahead.laps), (GapMode::RaceTime, 0));
    let want = crossing(ME, 4.0) - crossing(0, 4.0);
    let gap = ahead.gap_s.unwrap();
    assert!((gap - want).abs() < 0.06, "{gap} vs {want}");
    let trend = ahead.trend_s_per_lap.unwrap();
    assert!((trend - 3.0).abs() < 0.06, "three seconds a lap: {trend}");
    assert_eq!(ahead.their_last_lap_s, Some(81.0));
    let behind = b.behind.unwrap();
    assert_eq!(behind.car.driver, "Alan Turing");
    let gap = behind.gap_s.unwrap();
    let want = crossing(2, 4.0) - crossing(ME, 4.0);
    assert!((gap - want).abs() < 0.06, "{gap} vs {want}");

    let fuel = b.fuel.unwrap();
    assert_eq!(fuel.basis, FuelBasis::History);
    let per_lap = fuel.per_lap_l.unwrap();
    assert!((per_lap - 2.5).abs() < 0.01, "{per_lap}");
    let flow = race
        .frame()
        .unwrap()
        .player
        .as_ref()
        .unwrap()
        .fuel_use_lph
        .unwrap();
    // 2.5 L a lap of 84 s.
    assert!((flow - 2.5 / 84.0 * 3600.0).abs() < 0.5, "{flow}");

    // The player's laps: four full ones after the first.
    let laps = race.laps(&LapsParams::default()).unwrap();
    let full: Vec<(i32, Option<f64>, Option<u32>)> = laps
        .laps
        .iter()
        .map(|l| (l.lap, l.time_s, l.position))
        .collect();
    assert_eq!(full.len(), 4, "{full:?}");
    assert_eq!(
        full[1..],
        [
            (2, Some(84.0), Some(2)),
            (3, Some(84.0), Some(2)),
            (4, Some(84.0), Some(2))
        ]
    );
    // The first, from the grid ahead of the line, is shorter.
    assert_eq!(full[0], (1, Some(83.65), Some(2)));
    assert_eq!(laps.best_lap_s, Some(83.65));

    let standings = race.standings(&StandingsParams::default()).unwrap();
    let order: Vec<(Option<u32>, &str)> = standings
        .rows
        .iter()
        .map(|r| (r.car.position, r.car.driver.as_str()))
        .collect();
    assert_eq!(
        order,
        [
            (Some(1), "Grace Hopper"),
            (Some(2), "Ada Lovelace"),
            (Some(3), "Alan Turing")
        ]
    );

    // The sectors where the game's index changes, on the lap.
    let s = race.sectors(&SectorsParams::default()).unwrap();
    assert_eq!(s.basis, SectorBasis::GameLines);
    assert_eq!(s.starts.len(), 3);
    assert_eq!(s.starts[0], 0.0);
    let step = DT / LAP[ME];
    for (got, line) in s.starts[1..].iter().zip([1.0 / 3.0, 2.0 / 3.0]) {
        assert!(*got >= line && *got < line + step + 1e-6, "{:?}", s.starts);
    }
    let mine = s.rows.iter().find(|r| r.role == "you").unwrap();
    let ahead = s.rows.iter().find(|r| r.role == "ahead").unwrap();
    // Timed by the engine where the cars cross the lines, to a step.
    let near = |got: &[Option<f64>], want: f64| {
        got.len() == 3
            && got
                .iter()
                .all(|g| g.is_some_and(|g| (g - want).abs() < 0.02))
    };
    assert!(near(&mine.last, 28.0), "{:?}", mine.last);
    assert!(near(&ahead.last, 27.0), "{:?}", ahead.last);
    assert!(near(&s.delta, 1.0), "{:?}", s.delta);

    // The third car through the pit lane, and out.
    let pits: Vec<(String, f64)> = race
        .event_log()
        .last(200)
        .into_iter()
        .filter_map(|e| match e.kind {
            EventKind::PitEntry { car_idx: 9, .. } => Some(("in".into(), e.session_time_s)),
            EventKind::PitExit { car_idx: 9, .. } => Some(("out".into(), e.session_time_s)),
            _ => None,
        })
        .collect();
    assert_eq!(pits.len(), 2, "{pits:?}");
    assert_eq!(pits[0].0, "in");
    assert!((pits[0].1 - PIT.0).abs() < 1e-6, "{pits:?}");
    assert_eq!(pits[1].0, "out");
    assert!((pits[1].1 - PIT.1).abs() < 1e-6, "{pits:?}");
}

/// The game's broadcasting interface, faked on loopback: the source
/// registers, the fake answers, the cars come into the frames.
#[test]
fn a_fake_game_on_loopback() {
    let server = UdpSocket::bind("127.0.0.1:0").unwrap();
    server
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let config = Config {
        addr: server.local_addr().unwrap(),
        ..Config::default()
    };
    let (p, mut g, s) = pages();
    let images = [&p, &g, &s].map(|w: &Writer<'_>| MemoryImage::new(w.bytes.clone()));
    let mut src = AccSource::new(images[0].clone(), images[1].clone(), images[2].clone())
        .with_broadcast(Client::open(config).unwrap());

    let Poll::Frame(f) = src.poll(Duration::ZERO).unwrap() else {
        panic!("no frame")
    };
    assert_eq!(f.cars.len(), 3);
    assert_eq!(f.car(1).unwrap().driver, "Car 1", "nothing told yet");
    let mut buf = [0u8; 2048];
    let (n, client) = server.recv_from(&mut buf).unwrap();
    assert_eq!(buf[..n], broadcast::register("vibe-racing", "asd", 100, ""));

    let mut leader = broadcast::testutil::car(1, 1, 2, 0.45);
    leader.last = lap(1, Some(107_500), &[30_000, 40_000, 37_500]);
    for msg in [
        Inbound::Registration {
            connection_id: 7,
            success: true,
            readonly: false,
            error: String::new(),
        },
        Inbound::Realtime(session(10, 5)),
        Inbound::Track(TrackData {
            name: "Monza".into(),
            meters: 5793,
            ..TrackData::default()
        }),
        Inbound::EntryList {
            connection_id: 7,
            cars: vec![1, 5, 9],
        },
        Inbound::Entry(entry(1, 7, "Grace", "Hopper", 2)),
        Inbound::Entry(entry(5, 46, "Ada", "Lovelace", 30)),
        Inbound::Entry(entry(9, 22, "Alan", "Turing", 30)),
        Inbound::Car(leader),
        Inbound::Car(broadcast::testutil::car(5, 2, 2, 0.3)),
        Inbound::Car(broadcast::testutil::car(9, 3, 2, 0.2)),
    ] {
        server.send_to(&msg.encode(), client).unwrap();
    }
    g.set("packetId", 51.0);
    images[1].set(g.bytes.clone());
    let Poll::Frame(f) = src.poll(Duration::from_millis(500)).unwrap() else {
        panic!("no frame")
    };
    assert!(src.broadcast().unwrap().connection_id == Some(7));
    let leader = f.car(1).unwrap();
    assert_eq!(
        (leader.driver.as_str(), leader.number.as_str()),
        ("Grace Hopper", "7")
    );
    assert_eq!(leader.position, Some(1));
    assert_eq!(leader.extra.sector_s, [Some(30.0), Some(40.0), Some(37.5)]);
    assert_eq!(f.player_car().unwrap().number, "46");
    assert_eq!(f.car(9).unwrap().driver, "Alan Turing");
    let track = f.session.track.as_ref().unwrap();
    assert_eq!(track.length_m, Some(5793.0));

    // Registered: the entry list and the track are asked for.
    let mut asked = Vec::new();
    for _ in 0..2 {
        let (n, _) = server.recv_from(&mut buf).unwrap();
        asked.push(buf[..n].to_vec());
    }
    assert_eq!(
        asked,
        [
            broadcast::request_entry_list(7),
            broadcast::request_track_data(7)
        ]
    );

    let info = src.extras().unwrap().info.unwrap();
    assert_eq!(info["broadcast"]["connectionId"], 7);
    assert_eq!(info["broadcast"]["entryList"].as_array().unwrap().len(), 3);
    assert_eq!(info["broadcast"]["track"]["trackMeters"], 5793);

    // Gone from the game: unregistered.
    drop(src);
    let (n, _) = server.recv_from(&mut buf).unwrap();
    assert_eq!(buf[..n], broadcast::unregister(7));
}
