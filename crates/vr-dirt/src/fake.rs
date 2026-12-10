//! A made-up stage as the game would send it, for tests and fake games.

use vr_core::layout::Writer;

use crate::layout::PACKET;

/// A car mid-stage, in the packet's own units, as `(field, value)` pairs.
pub const MID_STAGE: &[(&str, f64)] = &[
    ("RunTime", 95.0),
    ("LapTime", 80.0),
    ("Distance", 2400.0),
    ("Progress", 0.375),
    ("Speed", 30.0),
    ("WheelSpeedRL", 31.0),
    ("WheelSpeedRR", 31.0),
    ("WheelSpeedFL", 30.0),
    ("WheelSpeedFR", 30.0),
    ("SuspRL", 64.0),
    ("SuspRR", 16.0),
    ("SuspFL", 32.0),
    ("SuspFR", 48.0),
    ("SuspVelFL", 125.0),
    ("Throttle", 0.75),
    ("Brake", 0.0),
    ("Clutch", 0.0),
    ("Gear", 4.0),
    ("GForceLat", 0.5),
    ("GForceLon", -0.25),
    ("CurrentLap", 0.0),
    ("Rpm", 650.0),
    ("BrakeTempFL", 300.0),
    ("BrakeTempRR", 250.0),
    ("LapsCompleted", 0.0),
    ("TotalLaps", 1.0),
    ("TrackLength", 6000.0),
    ("LastLapTime", 0.0),
    ("MaxRpm", 800.0),
    ("IdleRpm", 90.0),
    ("MaxGears", 6.0),
];

/// The datagram: [`MID_STAGE`] with `changes` on top.
pub fn packet(changes: &[(&str, f64)]) -> Vec<u8> {
    let mut w = Writer::new(&PACKET);
    for (name, v) in MID_STAGE.iter().chain(changes) {
        w.set(name, *v);
    }
    w.bytes
}
