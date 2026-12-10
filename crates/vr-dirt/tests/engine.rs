//! A DiRT stage through the analysis: wheelspin off the line is told from
//! the wheels' speeds, and the finished stage is the last lap.

use vr_dirt::{CAPABILITIES, State, fake};
use vr_engine::{RaceState, SourceKind};

#[test]
fn a_stage_with_wheelspin() {
    let mut st = RaceState::new("dirt", SourceKind::Live, CAPABILITIES);
    let mut game = State::default();
    let mut feed = |t: f64, changes: &[(&str, f64)]| {
        let mut all = vec![("RunTime", t), ("LapTime", t)];
        all.extend_from_slice(changes);
        let f = game
            .ingest(&fake::packet(&all), 1_000 + (t * 1000.0) as i64)
            .unwrap();
        st.ingest(f);
    };
    // Off the line on full throttle at 10 m/s, the rears spinning at 40 m/s.
    for i in 0..10 {
        let t = 1.0 + f64::from(i) * 0.1;
        feed(
            t,
            &[
                ("Speed", 10.0),
                ("Throttle", 1.0),
                ("WheelSpeedFL", 10.0),
                ("WheelSpeedFR", 10.0),
                ("WheelSpeedRL", 40.0),
                ("WheelSpeedRR", 40.0),
            ],
        );
    }
    // Gripping on, then the finish.
    feed(3.0, &[]);
    feed(
        312.5,
        &[
            ("LastLapTime", 312.5),
            ("LapsCompleted", 1.0),
            ("Progress", 1.0),
        ],
    );
    let events: Vec<serde_json::Value> = st
        .event_log()
        .last(50)
        .into_iter()
        .map(|e| serde_json::to_value(&e).unwrap())
        .collect();
    let spins: Vec<&serde_json::Value> = events
        .iter()
        .filter(|e| e["type"] == "wheel_spin")
        .collect();
    assert_eq!(spins.len(), 1, "{events:#?}");
    assert_eq!(spins[0]["wheel"], "lr");
    assert_eq!(spins[0]["axle"], "rear");
    let me = st.frame().and_then(|f| f.player_car()).cloned().unwrap();
    assert_eq!(me.last_lap_s, Some(312.5));
    assert_eq!(me.laps_completed, Some(1));
}
