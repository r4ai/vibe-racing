//! Live for Speed's packets through the analysis: laps, positions, gaps
//! and a pit stop come out as they do for any game.

use vr_core::{Capabilities, SessionKind};
use vr_engine::{EventKind, EventsParams, LapsParams, RaceApi, RaceState, SourceKind};
use vr_lfs::State;
use vr_lfs::fake::{self, Car, Gauge, Npl, Path};

const LAP_S: f64 = 80.0;
const HZ: f64 = 10.0;
const T0: i64 = 1_000_000;
/// Ada's stop: in at 2.95 laps, stopped at 2.98 for this long, out at 3.02.
const STOP_S: f64 = 20.0;
const PIT_IN: f64 = 2.95;
const STOP_AT: f64 = 2.98;
const PIT_OUT: f64 = 3.02;

/// Laps done by Ada (PLID 1, the player) at race time `t`.
fn ada(t: f64) -> f64 {
    let stop = STOP_AT * LAP_S;
    if t < stop {
        t / LAP_S
    } else if t < stop + STOP_S {
        STOP_AT
    } else {
        (t - STOP_S) / LAP_S
    }
}

/// When Ada reaches `q` laps.
fn ada_at(q: f64) -> f64 {
    if q <= STOP_AT {
        q * LAP_S
    } else {
        q * LAP_S + STOP_S
    }
}

/// Grace (PLID 2) runs 2 s ahead on the road.
fn grace(t: f64) -> f64 {
    (t + 2.0) / LAP_S
}

fn grace_at(q: f64) -> f64 {
    q * LAP_S - 2.0
}

fn ms(s: f64) -> u32 {
    (s * 1000.0).round() as u32
}

/// The timing lines (quarters: three splits and the line) passed between
/// `from` and `to` laps.
fn lines(plid: u8, from: f64, to: f64, at: fn(f64) -> f64) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut q = (from * 4.0).floor() + 1.0;
    while q <= (to * 4.0).floor() {
        let line = q / 4.0;
        let lap_start = at(line.ceil() - 1.0);
        let t = at(line);
        if q % 4.0 == 0.0 {
            out.push(fake::lap(
                plid,
                ms(t - at(line - 1.0)),
                ms(t),
                line as u16,
                u8::from(plid == 1 && line > STOP_AT),
                0,
            ));
        } else {
            out.push(fake::spx(plid, (q % 4.0) as u8, ms(t - lap_start), ms(t)));
        }
        q += 1.0;
    }
    out
}

fn node(laps: f64) -> u16 {
    let p = Path::default();
    ((f64::from(p.finish) + laps.fract() * f64::from(p.nodes)) as u16) % p.nodes
}

/// A five-lap race at Blackwood, run until Ada has done four laps, one
/// with a stop.
fn race() -> RaceState {
    let mut st = RaceState::new("lfs", SourceKind::Live, Capabilities::ALL);
    let mut game = State::default();
    game.set_insim(true);
    let mut me = Npl::new(1, "^1Ada", "11");
    me.ptype = 0;
    let mut setup = vec![
        fake::ver(),
        fake::sta(1, 5, 0, "BL1", 1),
        me.bytes(),
        Npl::new(2, "Grace", "7").bytes(),
        fake::rst(0, 5, 0, "BL1", Path::default(), 0),
        fake::reo(&[2, 1]),
    ];
    let mut prev = (0.0, grace(0.0));
    let frames = (345.0 * HZ) as usize;
    for i in 0..=frames {
        let t = i as f64 / HZ;
        let now = T0 + (t * 1000.0).round() as i64;
        let (a, g) = (ada(t), grace(t));
        let mut packets = std::mem::take(&mut setup);
        packets.extend(lines(1, prev.0, a, ada_at));
        packets.extend(lines(2, prev.1, g, grace_at));
        let passed = |at: f64| prev.0 < at && a >= at;
        if passed(PIT_IN) {
            packets.push(fake::pla(1, 1));
        }
        if passed(STOP_AT) {
            packets.push(fake::pit(1, 2, 1, [2; 4]));
        }
        if prev.0 == STOP_AT && a > STOP_AT {
            packets.push(fake::psf(1, ms(STOP_S)));
        }
        if passed(PIT_OUT) {
            packets.push(fake::pla(1, 0));
        }
        prev = (a, g);
        packets.push(fake::mci(&[
            Car {
                plid: 1,
                node: node(a),
                lap: a as u16 + 1,
                position: 2,
                speed_mps: if a == STOP_AT { 0.0 } else { 45.0 },
                ..Default::default()
            },
            Car {
                plid: 2,
                node: node(g),
                lap: g as u16 + 1,
                position: 1,
                speed_mps: 45.0,
                ..Default::default()
            },
        ]));
        for p in packets {
            // Once OutGauge is flowing it makes the frames, not InSim.
            let f = game.insim(&p, now);
            assert!(i == 0 || f.is_none(), "InSim frame at {t}");
        }
        let gauge = Gauge {
            time_ms: ms(t),
            speed_mps: if a == STOP_AT { 0.0 } else { 45.0 },
            ..Default::default()
        };
        let f = game.udp(&gauge.bytes(), now).expect("a frame");
        st.ingest_at(f, now);
    }
    st
}

#[test]
fn laps_positions_gaps_and_a_pit_stop() {
    let st = race();
    let f = st.frame().unwrap();
    assert_eq!(f.session.kind, SessionKind::Race);
    assert_eq!(f.session.time_s, 345.0);

    let laps = st.laps(&LapsParams::default()).unwrap();
    let times: Vec<f64> = laps.laps.iter().filter_map(|l| l.time_s).collect();
    assert_eq!(times, [80.0, 80.0, 100.0, 80.0], "{laps:?}");
    let pits: Vec<bool> = laps.laps.iter().map(|l| l.pit).collect();
    assert_eq!(pits, [false, false, true, true], "in-lap and out-lap");
    assert_eq!(laps.best_lap_s, Some(80.0));

    let s = st.standings(&Default::default()).unwrap();
    let rows: Vec<(&str, Option<i32>, Option<f64>)> = s
        .rows
        .iter()
        .map(|r| (r.car.driver.as_str(), r.laps_completed, r.gap_to_leader_s))
        .collect();
    // Ada was 2 s behind and lost 20 s in the stop: 22 s at the line.
    assert_eq!(
        rows,
        [("Grace", Some(4), Some(0.0)), ("Ada", Some(4), Some(22.0))]
    );
    assert!(s.rows[1].is_player);
    assert_eq!(s.rows[1].grid_position, Some(2));
    assert_eq!(s.rows[0].grid_position, Some(1));
    assert_eq!(s.rows[1].last_lap_s, Some(80.0));
    assert_eq!(s.rows[0].car.number, "7");

    let gaps = st.gaps(&Default::default()).unwrap();
    let ahead = gaps.ahead.unwrap();
    assert_eq!(ahead.car.driver, "Grace");
    assert_eq!(ahead.gap_s, Some(22.0));
    assert!(gaps.behind.is_none());

    let events = st.events(&EventsParams::default()).unwrap().events;
    let pit: Vec<(f64, bool)> = events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::PitEntry { is_player, .. } => Some((e.session_time_s, *is_player)),
            EventKind::PitExit { is_player, .. } => Some((e.session_time_s, !*is_player)),
            _ => None,
        })
        .collect();
    // In at 2.95 laps (236 s), out at 3.02 (261.6 s), each at the first
    // frame after.
    assert_eq!(pit.len(), 2, "{events:?}");
    assert_eq!(pit[0], (236.0, true));
    assert!((pit[1].0 - 261.6).abs() < 1e-9 && !pit[1].1, "{pit:?}");

    let brief = st.brief().unwrap().to_text();
    assert!(brief.starts_with("[lfs live"), "{brief}");
    assert!(brief.contains("Blackwood"), "{brief}");
}
