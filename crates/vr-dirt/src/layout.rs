//! The byte layout of the "extradata 3" packet: 66 little-endian floats,
//! named as Codemasters' motion-platform documentation and the community
//! references name them (`ErlerPhilipp/dr2_logger`, `udp_data.py`). Wheels
//! come rear first: RL, RR, FL, FR.

use std::sync::LazyLock;

use vr_core::layout::{Layout, Ty, def};

/// The packet's length.
pub const SIZE: usize = 264;

/// The wheels as the packet names them, in the frames' order (LF, RF, LR,
/// RR).
pub const WHEELS: [&str; 4] = ["FL", "FR", "RL", "RR"];

/// One float of each wheel, in the packet's order: RL, RR, FL, FR.
macro_rules! wheels {
    ($name:literal, $unit:literal) => {
        [
            def(concat!($name, "RL"), Ty::F32).unit($unit),
            def(concat!($name, "RR"), Ty::F32).unit($unit),
            def(concat!($name, "FL"), Ty::F32).unit($unit),
            def(concat!($name, "FR"), Ty::F32).unit($unit),
        ]
    };
}

pub static PACKET: LazyLock<Layout> = LazyLock::new(|| {
    let mut d = vec![
        def("RunTime", Ty::F32)
            .unit("s")
            .desc("Since the stage loaded"),
        def("LapTime", Ty::F32)
            .unit("s")
            .desc("The stage clock, from the start"),
        def("Distance", Ty::F32)
            .unit("m")
            .desc("Driven on this stage or lap"),
        def("Progress", Ty::F32).desc("Of the stage or lap, 0..1"),
        def("PosX", Ty::F32).unit("m"),
        def("PosY", Ty::F32).unit("m"),
        def("PosZ", Ty::F32).unit("m"),
        def("Speed", Ty::F32).unit("m/s"),
        def("VelX", Ty::F32).unit("m/s").desc("World space"),
        def("VelY", Ty::F32).unit("m/s").desc("World space"),
        def("VelZ", Ty::F32).unit("m/s").desc("World space"),
        def("RollX", Ty::F32),
        def("RollY", Ty::F32),
        def("RollZ", Ty::F32),
        def("PitchX", Ty::F32),
        def("PitchY", Ty::F32),
        def("PitchZ", Ty::F32),
    ];
    d.extend(wheels!("Susp", "mm"));
    d.extend(wheels!("SuspVel", "mm/s"));
    d.extend(wheels!("WheelSpeed", "m/s"));
    d.extend([
        def("Throttle", Ty::F32).desc("0..1"),
        def("Steering", Ty::F32).desc("-1 left .. 1 right"),
        def("Brake", Ty::F32).desc("0..1"),
        def("Clutch", Ty::F32).desc("0..1"),
        def("Gear", Ty::F32).desc("0 neutral, 1.. forward, 10 reverse"),
        def("GForceLat", Ty::F32).unit("g"),
        def("GForceLon", Ty::F32).unit("g"),
        def("CurrentLap", Ty::F32).desc("From 0"),
        def("Rpm", Ty::F32).unit("rpm/10"),
        def("SliProSupport", Ty::F32),
        def("CarPos", Ty::F32).desc("Race position; 0 on rally stages"),
        def("KersLevel", Ty::F32),
        def("KersMaxLevel", Ty::F32),
        def("Drs", Ty::F32),
        def("TractionControl", Ty::F32),
        def("AntiLockBrakes", Ty::F32),
        def("FuelInTank", Ty::F32).desc("0 in DiRT Rally 2.0"),
        def("FuelCapacity", Ty::F32).desc("0 in DiRT Rally 2.0"),
        def("InPit", Ty::F32).desc("Unreliable in DiRT Rally 2.0"),
        def("Sector", Ty::F32).desc("The split being driven, from 0"),
        def("Sector1Time", Ty::F32).unit("s"),
        def("Sector2Time", Ty::F32).unit("s"),
    ]);
    d.extend(wheels!("BrakeTemp", "C"));
    d.extend(wheels!("TyrePressure", "psi"));
    d.extend([
        def("LapsCompleted", Ty::F32).desc("Stages or laps done"),
        def("TotalLaps", Ty::F32).desc("Stages or laps in the event"),
        def("TrackLength", Ty::F32).unit("m"),
        def("LastLapTime", Ty::F32)
            .unit("s")
            .desc("The finished stage's or lap's time"),
        def("MaxRpm", Ty::F32).unit("rpm/10"),
        def("IdleRpm", Ty::F32).unit("rpm/10"),
        def("MaxGears", Ty::F32),
    ]);
    Layout::new("dirt-extradata3", 1, &d)
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_packet_is_66_floats() {
        let l = &*PACKET;
        assert_eq!(l.size, SIZE);
        let at = |n: &str| l.field(n).unwrap().offset;
        assert_eq!(at("Speed"), 28);
        assert_eq!(at("SuspRL"), 68);
        assert_eq!(at("WheelSpeedRL"), 100);
        assert_eq!(at("WheelSpeedFR"), 112);
        assert_eq!(at("Throttle"), 116);
        assert_eq!(at("Gear"), 132);
        assert_eq!(at("Rpm"), 148);
        assert_eq!(at("CarPos"), 156);
        assert_eq!(at("Sector"), 192);
        assert_eq!(at("BrakeTempRL"), 204);
        assert_eq!(at("BrakeTempFR"), 216);
        assert_eq!(at("LapsCompleted"), 236);
        assert_eq!(at("TrackLength"), 244);
        assert_eq!(at("LastLapTime"), 248);
        assert_eq!(at("MaxGears"), 260);
    }
}
