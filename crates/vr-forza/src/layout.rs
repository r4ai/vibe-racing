//! The byte layouts of the Forza "Data Out" packets.
//!
//! One packet is one C struct, packed (no padding), little-endian, with the
//! names of the official documentation. The games send four of them, told
//! apart only by their length:
//!
//! | Bytes     | Format                                  | Games                    |
//! | --------- | --------------------------------------- | ------------------------ |
//! | 232       | Sled                                    | FM7, Forza Motorsport    |
//! | 311       | Sled + Dash                             | FM7                      |
//! | 323 / 324 | Sled + 12 Horizon bytes + Dash (+ 1)    | FH4, FH5, FH6            |
//! | 331       | Sled + Dash + tyre wear + track ordinal | Forza Motorsport (2023)  |

use std::sync::LazyLock;

use vr_core::layout::{Def, Layout, Ty, def, pad};

/// One value of each wheel: FL, FR, RL, RR (the frames' LF, RF, LR, RR).
macro_rules! wheels {
    ($name:literal, $ty:expr, $unit:literal, $desc:literal) => {
        [
            def(concat!($name, "FrontLeft"), $ty)
                .unit($unit)
                .desc($desc),
            def(concat!($name, "FrontRight"), $ty)
                .unit($unit)
                .desc($desc),
            def(concat!($name, "RearLeft"), $ty).unit($unit).desc($desc),
            def(concat!($name, "RearRight"), $ty)
                .unit($unit)
                .desc($desc),
        ]
    };
}

/// The wheels as the packet names them, in the frames' order.
pub const WHEELS: [&str; 4] = ["FrontLeft", "FrontRight", "RearLeft", "RearRight"];

/// The Sled struct: what every format starts with.
fn sled() -> Vec<Def> {
    let mut d = vec![
        def("IsRaceOn", Ty::I32).desc("1 when the race is on, 0 in menus or when stopped"),
        def("TimestampMS", Ty::U32)
            .unit("ms")
            .desc("Can overflow to 0 eventually"),
        def("EngineMaxRpm", Ty::F32).unit("rpm"),
        def("EngineIdleRpm", Ty::F32).unit("rpm"),
        def("CurrentEngineRpm", Ty::F32).unit("rpm"),
        def("AccelerationX", Ty::F32)
            .unit("m/s^2")
            .desc("Car's local space: X right"),
        def("AccelerationY", Ty::F32)
            .unit("m/s^2")
            .desc("Car's local space: Y up"),
        def("AccelerationZ", Ty::F32)
            .unit("m/s^2")
            .desc("Car's local space: Z forward"),
        def("VelocityX", Ty::F32)
            .unit("m/s")
            .desc("Car's local space: X right"),
        def("VelocityY", Ty::F32)
            .unit("m/s")
            .desc("Car's local space: Y up"),
        def("VelocityZ", Ty::F32)
            .unit("m/s")
            .desc("Car's local space: Z forward"),
        def("AngularVelocityX", Ty::F32).unit("rad/s").desc("Pitch"),
        def("AngularVelocityY", Ty::F32).unit("rad/s").desc("Yaw"),
        def("AngularVelocityZ", Ty::F32).unit("rad/s").desc("Roll"),
        def("Yaw", Ty::F32).unit("rad"),
        def("Pitch", Ty::F32).unit("rad"),
        def("Roll", Ty::F32).unit("rad"),
    ];
    d.extend(wheels!(
        "NormalizedSuspensionTravel",
        Ty::F32,
        "",
        "0 max stretch, 1 max compression"
    ));
    d.extend(wheels!(
        "TireSlipRatio",
        Ty::F32,
        "",
        "0 full grip, |ratio| > 1 loss of grip"
    ));
    d.extend(wheels!("WheelRotationSpeed", Ty::F32, "rad/s", ""));
    d.extend(wheels!(
        "WheelOnRumbleStrip",
        Ty::I32,
        "",
        "1 on a rumble strip, 0 off"
    ));
    d.extend(wheels!(
        "WheelInPuddleDepth",
        Ty::F32,
        "",
        "0..1, 1 the deepest puddle"
    ));
    d.extend(wheels!(
        "SurfaceRumble",
        Ty::F32,
        "",
        "Non-dimensional, for force feedback"
    ));
    d.extend(wheels!(
        "TireSlipAngle",
        Ty::F32,
        "",
        "0 full grip, |angle| > 1 loss of grip"
    ));
    d.extend(wheels!(
        "TireCombinedSlip",
        Ty::F32,
        "",
        "0 full grip, |slip| > 1 loss of grip"
    ));
    d.extend(wheels!("SuspensionTravelMeters", Ty::F32, "m", ""));
    d.extend([
        def("CarOrdinal", Ty::I32).desc("Unique id of the car make and model"),
        def("CarClass", Ty::I32).desc("0 (D, worst) to 7 (X, best)"),
        def("CarPerformanceIndex", Ty::I32).desc("100 (worst) to 999 (best)"),
        def("DrivetrainType", Ty::I32).desc("0 FWD, 1 RWD, 2 AWD"),
        def("NumCylinders", Ty::I32),
    ]);
    d
}

/// What Forza Horizon puts between the Sled and the Dash fields (FH6 names).
fn horizon() -> [Def; 3] {
    [
        def("CarGroup", Ty::I32).desc("Car category (FH4/FH5: CarCategory)"),
        def("SmashableVelDiff", Ty::F32)
            .unit("m/s")
            .desc("FH6; undocumented in FH4/FH5"),
        def("SmashableMass", Ty::F32)
            .unit("kg")
            .desc("FH6; undocumented in FH4/FH5"),
    ]
}

/// The Dash fields after the Sled.
fn dash() -> Vec<Def> {
    let mut d = vec![
        def("PositionX", Ty::F32).unit("m").desc("World space"),
        def("PositionY", Ty::F32).unit("m").desc("World space"),
        def("PositionZ", Ty::F32).unit("m").desc("World space"),
        def("Speed", Ty::F32).unit("m/s"),
        def("Power", Ty::F32).unit("W"),
        def("Torque", Ty::F32).unit("N*m"),
    ];
    d.extend(wheels!("TireTemp", Ty::F32, "degF", ""));
    d.extend([
        def("Boost", Ty::F32).unit("psi").desc("Above atmospheric"),
        def("Fuel", Ty::F32).desc("0 empty, 1 full"),
        def("DistanceTraveled", Ty::F32).unit("m"),
        def("BestLap", Ty::F32)
            .unit("s")
            .desc("0 if not applicable"),
        def("LastLap", Ty::F32)
            .unit("s")
            .desc("0 if not applicable"),
        def("CurrentLap", Ty::F32)
            .unit("s")
            .desc("0 if not applicable"),
        def("CurrentRaceTime", Ty::F32).unit("s"),
        def("LapNumber", Ty::U16).desc("Laps completed"),
        def("RacePosition", Ty::U8),
        def("Accel", Ty::U8).desc("0..255"),
        def("Brake", Ty::U8).desc("0..255"),
        def("Clutch", Ty::U8).desc("0..255"),
        def("HandBrake", Ty::U8).desc("0..255"),
        def("Gear", Ty::U8).desc("0 reverse, 1.. forward"),
        def("Steer", Ty::I8).desc("-127 full left, 127 full right"),
        def("NormalizedDrivingLine", Ty::I8).desc("-127..127"),
        def("NormalizedAIBrakeDifference", Ty::I8).desc("-127..127"),
    ]);
    d
}

/// What Forza Motorsport (2023) adds after the Dash fields.
fn motorsport() -> Vec<Def> {
    let mut d = wheels!("TireWear", Ty::F32, "", "0 new, 1 fully worn").to_vec();
    d.push(def("TrackOrdinal", Ty::I32).desc("Id of the track"));
    d
}

fn layout(name: &'static str, parts: &[&[Def]]) -> Layout {
    Layout::new(name, 1, &parts.concat())
}

pub static SLED: LazyLock<Layout> = LazyLock::new(|| layout("Sled", &[&sled()]));
pub static DASH: LazyLock<Layout> = LazyLock::new(|| layout("Dash", &[&sled(), &dash()]));
pub static HORIZON: LazyLock<Layout> = LazyLock::new(|| {
    layout(
        "HorizonDash",
        &[&sled(), &horizon(), &dash(), &[pad("trailing", 1)]],
    )
});
pub static MOTORSPORT: LazyLock<Layout> =
    LazyLock::new(|| layout("MotorsportDash", &[&sled(), &dash(), &motorsport()]));

/// Which packet arrived, by its length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// 232 bytes: motion only (FM7, Forza Motorsport).
    Sled,
    /// 311 bytes: Forza Motorsport 7's Dash.
    Dash,
    /// 324 bytes (323 in early FH4 builds): Forza Horizon's Dash.
    Horizon,
    /// 331 bytes: Forza Motorsport (2023)'s Dash, with tyre wear and track.
    Motorsport,
}

impl Format {
    pub fn of(len: usize) -> Option<Self> {
        match len {
            232 => Some(Self::Sled),
            311 => Some(Self::Dash),
            323 | 324 => Some(Self::Horizon),
            331 => Some(Self::Motorsport),
            _ => None,
        }
    }

    pub fn layout(self) -> &'static Layout {
        match self {
            Self::Sled => &SLED,
            Self::Dash => &DASH,
            Self::Horizon => &HORIZON,
            Self::Motorsport => &MOTORSPORT,
        }
    }

    /// As `Extras.info` names it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Sled => "sled",
            Self::Dash => "dash",
            Self::Horizon => "horizon dash",
            Self::Motorsport => "motorsport dash",
        }
    }

    /// The games that send it.
    pub fn games(self) -> &'static str {
        match self {
            Self::Sled => "Forza Motorsport 7 / Forza Motorsport (2023)",
            Self::Dash => "Forza Motorsport 7",
            Self::Horizon => "Forza Horizon 4 / 5 / 6",
            Self::Motorsport => "Forza Motorsport (2023)",
        }
    }
}

#[cfg(test)]
mod tests {
    use vr_core::layout::{View, Writer};

    use super::*;

    fn offset(l: &Layout, name: &str) -> usize {
        l.field(name).unwrap().offset
    }

    #[test]
    fn sizes_follow_the_length_of_each_format() {
        assert_eq!(SLED.size, 232);
        assert_eq!(DASH.size, 311);
        assert_eq!(HORIZON.size, 324);
        assert_eq!(MOTORSPORT.size, 331);
        for (len, f) in [
            (232, Format::Sled),
            (311, Format::Dash),
            (323, Format::Horizon),
            (324, Format::Horizon),
            (331, Format::Motorsport),
        ] {
            assert_eq!(Format::of(len), Some(f), "{len}");
        }
        for len in [0, 231, 233, 310, 312, 322, 325, 330, 332, 1500] {
            assert_eq!(Format::of(len), None, "{len}");
        }
        for f in [
            Format::Sled,
            Format::Dash,
            Format::Horizon,
            Format::Motorsport,
        ] {
            assert!(f.layout().size >= 232);
        }
        assert_eq!(Format::Sled.layout().size, 232);
        assert_eq!(Format::Dash.layout().size, 311);
        assert_eq!(Format::Horizon.layout().size, 324);
        assert_eq!(Format::Motorsport.layout().size, 331);
    }

    #[test]
    fn offsets_follow_the_packed_struct() {
        // The Sled, the same in every format.
        for l in [&*SLED, &*DASH, &*HORIZON, &*MOTORSPORT] {
            assert_eq!(offset(l, "IsRaceOn"), 0);
            assert_eq!(offset(l, "CurrentEngineRpm"), 16);
            assert_eq!(offset(l, "AccelerationX"), 20);
            assert_eq!(offset(l, "VelocityX"), 32);
            assert_eq!(offset(l, "AngularVelocityY"), 48);
            assert_eq!(offset(l, "NormalizedSuspensionTravelFrontLeft"), 68);
            assert_eq!(offset(l, "TireSlipRatioFrontLeft"), 84);
            assert_eq!(offset(l, "WheelRotationSpeedFrontLeft"), 100);
            assert_eq!(offset(l, "WheelOnRumbleStripFrontLeft"), 116);
            assert_eq!(offset(l, "WheelInPuddleDepthFrontLeft"), 132);
            assert_eq!(offset(l, "SurfaceRumbleFrontLeft"), 148);
            assert_eq!(offset(l, "TireSlipAngleFrontLeft"), 164);
            assert_eq!(offset(l, "TireCombinedSlipFrontLeft"), 180);
            assert_eq!(offset(l, "SuspensionTravelMetersRearRight"), 208);
            assert_eq!(offset(l, "CarOrdinal"), 212);
            assert_eq!(offset(l, "NumCylinders"), 228);
        }
        // Motorsport: the Dash right after the Sled.
        for l in [&*DASH, &*MOTORSPORT] {
            assert_eq!(offset(l, "PositionX"), 232);
            assert_eq!(offset(l, "Speed"), 244);
            assert_eq!(offset(l, "TireTempFrontLeft"), 256);
            assert_eq!(offset(l, "Fuel"), 276);
            assert_eq!(offset(l, "BestLap"), 284);
            assert_eq!(offset(l, "CurrentRaceTime"), 296);
            assert_eq!(offset(l, "LapNumber"), 300);
            assert_eq!(offset(l, "RacePosition"), 302);
            assert_eq!(offset(l, "Gear"), 307);
            assert_eq!(offset(l, "Steer"), 308);
            assert_eq!(offset(l, "NormalizedAIBrakeDifference"), 310);
        }
        assert_eq!(offset(&MOTORSPORT, "TireWearFrontLeft"), 311);
        assert_eq!(offset(&MOTORSPORT, "TireWearRearRight"), 323);
        assert_eq!(offset(&MOTORSPORT, "TrackOrdinal"), 327);
        // Horizon: 12 bytes more before the Dash.
        assert_eq!(offset(&HORIZON, "CarGroup"), 232);
        assert_eq!(offset(&HORIZON, "SmashableMass"), 240);
        assert_eq!(offset(&HORIZON, "PositionX"), 244);
        assert_eq!(offset(&HORIZON, "Speed"), 256);
        assert_eq!(offset(&HORIZON, "TireTempFrontLeft"), 268);
        assert_eq!(offset(&HORIZON, "Fuel"), 288);
        assert_eq!(offset(&HORIZON, "LapNumber"), 312);
        assert_eq!(offset(&HORIZON, "Gear"), 319);
        assert_eq!(offset(&HORIZON, "NormalizedAIBrakeDifference"), 322);
        assert!(HORIZON.field("TireWearFrontLeft").is_none());
        assert!(SLED.field("Speed").is_none());
    }

    #[test]
    fn names_and_units() {
        assert_eq!(Format::Sled.name(), "sled");
        assert_eq!(Format::Dash.name(), "dash");
        assert_eq!(Format::Horizon.name(), "horizon dash");
        assert_eq!(Format::Motorsport.name(), "motorsport dash");
        assert_eq!(
            Format::Sled.games(),
            "Forza Motorsport 7 / Forza Motorsport (2023)"
        );
        assert_eq!(Format::Dash.games(), "Forza Motorsport 7");
        assert_eq!(Format::Horizon.games(), "Forza Horizon 4 / 5 / 6");
        assert_eq!(Format::Motorsport.games(), "Forza Motorsport (2023)");
        let f = MOTORSPORT.field("TireTempRearLeft").unwrap();
        assert_eq!((f.unit, f.desc), ("degF", ""));
        let f = MOTORSPORT.field("TireWearRearRight").unwrap();
        assert_eq!(f.desc, "0 new, 1 fully worn");
        assert!(HORIZON.field("trailing").unwrap().hidden);
    }

    #[test]
    fn reads_what_was_written_at_unaligned_offsets() {
        let mut w = Writer::new(&MOTORSPORT);
        w.set("TireWearFrontRight", 0.25)
            .set("TrackOrdinal", 860.0)
            .set("Steer", -127.0)
            .set("LapNumber", 65535.0);
        let v = View::new(&MOTORSPORT, &w.bytes);
        assert_eq!(v.f64("TireWearFrontRight"), Some(0.25));
        assert_eq!(v.i32("TrackOrdinal"), Some(860));
        assert_eq!(v.i32("Steer"), Some(-127));
        assert_eq!(v.i32("LapNumber"), Some(65535));
    }
}
