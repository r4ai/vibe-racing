//! `r3e_shared` from the game's `r3e.h` (major version 3), declared once
//! under `#pragma pack(push, 1)`.
//!
//! The game says where the car list starts (`AllDriversOffset`, the offset of
//! `NumCars`) and how big one `DriverData` is (`DriverDataSize`), so the cars
//! are read with the game's own numbers. The fields before them are read
//! only when the game's `NumCars` sits where this table puts it.

use std::sync::LazyLock;

use vr_core::layout::{Def, Layout, Ty, View, def};

/// The struct version this table follows.
pub const VERSION_MAJOR: i64 = 3;
pub const VERSION_MINOR: i64 = 5;
/// Cars in `DriverData`.
pub const MAX_CARS: usize = 128;

/// A struct of `parts`, every one of type `ty` and unit `unit`. Only called
/// while a table is built, once per process, so it may live as long.
fn of(name: &'static str, ty: Ty, parts: &[&'static str], unit: &'static str) -> Ty {
    let defs: Vec<Def> = parts.iter().map(|p| def(p, ty).unit(unit)).collect();
    Ty::Struct(Box::leak(Box::new(Layout::new(name, 1, &defs))))
}

/// Seconds, -1 when none is pending.
fn timed(name: &'static str, ty: Ty, parts: &[&'static str]) -> Layout {
    let defs: Vec<Def> = parts
        .iter()
        .map(|p| def(p, ty).unit("s").desc("-1 none pending"))
        .collect();
    Layout::new(name, 1, &defs)
}

fn struct_of(name: &'static str, ty: Ty, parts: &[&'static str]) -> Layout {
    let defs: Vec<Def> = parts.iter().map(|p| def(p, ty)).collect();
    Layout::new(name, 1, &defs)
}

const XYZ: [&str; 3] = ["X", "Y", "Z"];
const SECTORS: [&str; 3] = ["Sector1", "Sector2", "Sector3"];
const TIRES: [&str; 4] = ["FrontLeft", "FrontRight", "RearLeft", "RearRight"];

static SECTORS_I32: LazyLock<Layout> =
    LazyLock::new(|| struct_of("Sectors<i32>", Ty::I32, &SECTORS));
static TIRE_I32: LazyLock<Layout> = LazyLock::new(|| struct_of("TireData<i32>", Ty::I32, &TIRES));

static TIRE_TEMP_INFO: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(
        "TireTempInformation",
        1,
        &[
            def(
                "CurrentTemp",
                of(
                    "TireTemperature<f32>",
                    Ty::F32,
                    &["Left", "Center", "Right"],
                    "°C",
                ),
            ),
            def("OptimalTemp", Ty::F32).unit("°C"),
            def("ColdTemp", Ty::F32).unit("°C"),
            def("HotTemp", Ty::F32).unit("°C"),
        ],
    )
});

static BRAKE_TEMP_INFO: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(
        "BrakeTempInformation",
        1,
        &[
            def("CurrentTemp", Ty::F32).unit("°C"),
            def("OptimalTemp", Ty::F32).unit("°C"),
            def("ColdTemp", Ty::F32).unit("°C"),
            def("HotTemp", Ty::F32).unit("°C"),
        ],
    )
});

static TIRE_TEMPS: LazyLock<Layout> = LazyLock::new(|| {
    struct_of(
        "TireData<TireTempInformation>",
        Ty::Struct(&TIRE_TEMP_INFO),
        &TIRES,
    )
});
static BRAKE_TEMPS: LazyLock<Layout> = LazyLock::new(|| {
    struct_of(
        "TireData<BrakeTempInformation>",
        Ty::Struct(&BRAKE_TEMP_INFO),
        &TIRES,
    )
});

static PLAYER: LazyLock<Layout> = LazyLock::new(|| {
    let v = |u| of("Vector3<f64>", Ty::F64, &XYZ, u);
    let t = |u| of("TireData<f64>", Ty::F64, &TIRES, u);
    Layout::new(
        "PlayerData",
        1,
        &[
            def("UserId", Ty::I32),
            def("GameSimulationTicks", Ty::I32).unit("1/400 s"),
            def("GameSimulationTime", Ty::F64).unit("s"),
            def("Position", v("m")),
            def("Velocity", v("m/s")),
            def("LocalVelocity", v("m/s")),
            def("Acceleration", v("m/s²")),
            def("LocalAcceleration", v("m/s²")),
            def("Orientation", v("rad")),
            def("Rotation", v("")),
            def("AngularAcceleration", v("")),
            def("AngularVelocity", v("rad/s")),
            def("LocalAngularVelocity", v("rad/s")),
            def("LocalGforce", v("G")),
            def("SteeringForce", Ty::F64),
            def("SteeringForcePercentage", Ty::F64),
            def("EngineTorque", Ty::F64).unit("N·m"),
            def("CurrentDownforce", Ty::F64).unit("N"),
            def("Voltage", Ty::F64),
            def("ErsLevel", Ty::F64),
            def("PowerMguH", Ty::F64),
            def("PowerMguK", Ty::F64),
            def("TorqueMguK", Ty::F64),
            def("SuspensionDeflection", t("m")),
            def("SuspensionVelocity", t("m/s")),
            def("Camber", t("rad")),
            def("RideHeight", t("m")),
            def("FrontWingHeight", Ty::F64).unit("m"),
            def("FrontRollAngle", Ty::F64).unit("rad"),
            def("RearRollAngle", Ty::F64).unit("rad"),
            def("ThirdSpringSuspensionDeflectionFront", Ty::F64).unit("m"),
            def("ThirdSpringSuspensionVelocityFront", Ty::F64).unit("m/s"),
            def("ThirdSpringSuspensionDeflectionRear", Ty::F64).unit("m"),
            def("ThirdSpringSuspensionVelocityRear", Ty::F64).unit("m/s"),
            def("Unused1", Ty::F64).hidden(),
            def("Unused2", Ty::F64).hidden(),
            def("Unused3", Ty::F64).hidden(),
        ],
    )
});

static FLAGS: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(
        "Flags",
        1,
        &[
            def("Yellow", Ty::I32).desc("-1 n/a, 0 no, 1 yes"),
            def("YellowCausedIt", Ty::I32),
            def("YellowOvertake", Ty::I32),
            def("YellowPositionsGained", Ty::I32),
            def("SectorYellow", Ty::Struct(&SECTORS_I32)),
            def("ClosestYellowDistanceIntoTrack", Ty::F32).unit("m"),
            def("Blue", Ty::I32),
            def("Black", Ty::I32),
            def("Green", Ty::I32),
            def("Checkered", Ty::I32),
            def("White", Ty::I32),
            def("BlackAndWhite", Ty::I32)
                .desc("0 no, 1-2 blue flag warning, 3 wrong way, 4 cutting"),
        ],
    )
});

static CAR_DAMAGE: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(
        "CarDamage",
        1,
        &[
            def("Engine", Ty::F32).desc("1 whole .. 0 destroyed"),
            def("Transmission", Ty::F32).desc("1 whole .. 0 destroyed"),
            def("Aerodynamics", Ty::F32).desc("1 whole .. 0 destroyed"),
            def("Suspension", Ty::F32).desc("1 whole .. 0 destroyed"),
            def("Unused1", Ty::F32).hidden(),
            def("Unused2", Ty::F32).hidden(),
        ],
    )
});

static PIT_MENU_STATE: LazyLock<Layout> = LazyLock::new(|| {
    struct_of(
        "PitMenuState",
        Ty::I32,
        &[
            "Preset",
            "Penalty",
            "Driverchange",
            "Fuel",
            "FrontTires",
            "RearTires",
            "Body",
            "FrontWing",
            "RearWing",
            "Suspension",
            "RequestPit",
            "CancelPitRequest",
        ],
    )
});

static PENALTIES: LazyLock<Layout> = LazyLock::new(|| {
    timed(
        "CutTrackPenalties",
        Ty::F32,
        &[
            "DriveThrough",
            "StopAndGo",
            "PitStop",
            "TimeDeduction",
            "SlowDown",
        ],
    )
});

static DRS: LazyLock<Layout> = LazyLock::new(|| {
    struct_of(
        "DRS",
        Ty::I32,
        &["Equipped", "Available", "NumActivationsLeft", "Engaged"],
    )
});

static PUSH_TO_PASS: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(
        "PushToPass",
        1,
        &[
            def("Available", Ty::I32).desc("-1 n/a, 1 yes, 2 charging, 3 charged"),
            def("Engaged", Ty::I32),
            def("AmountLeft", Ty::I32),
            def("EngagedTimeLeft", Ty::F32).unit("s"),
            def("WaitTimeLeft", Ty::F32).unit("s"),
        ],
    )
});

static AID_SETTINGS: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(
        "AidSettings",
        1,
        &[
            def("Abs", Ty::I32).desc("-1 n/a, 0 off, 1 on, 5 active"),
            def("Tc", Ty::I32).desc("-1 n/a, 0 off, 1 on, 5 active"),
            def("Esp", Ty::I32),
            def("Countersteer", Ty::I32),
            def("Cornering", Ty::I32),
        ],
    )
});

static DRIVER_INFO: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(
        "DriverInfo",
        1,
        &[
            def("Name", Ty::Str(64)),
            def("CarNumber", Ty::I32),
            def("ClassId", Ty::I32),
            def("ModelId", Ty::I32),
            def("TeamId", Ty::I32),
            def("LiveryId", Ty::I32),
            def("ManufacturerId", Ty::I32),
            def("UserId", Ty::I32),
            def("SlotId", Ty::I32),
            def("ClassPerformanceIndex", Ty::I32),
            def("EngineType", Ty::I32).desc("0 combustion, 1 electric, 2 hybrid"),
            def("CarWidth", Ty::F32).unit("m"),
            def("CarLength", Ty::F32).unit("m"),
            def("Rating", Ty::F32),
            def("Reputation", Ty::F32),
            def("Unused1", Ty::F32).hidden(),
            def("Unused2", Ty::F32).hidden(),
        ],
    )
});

/// One car of `DriverData[128]`.
pub static DRIVER: LazyLock<Layout> = LazyLock::new(|| {
    let s = |u| of("Sectors<f32>", Ty::F32, &SECTORS, u);
    let v = |u| of("Vector3<f32>", Ty::F32, &XYZ, u);
    Layout::new(
        "DriverData",
        1,
        &[
            def("DriverInfo", Ty::Struct(&DRIVER_INFO)),
            def("FinishStatus", Ty::I32)
                .desc("0 running, 1 finished, 2 DNF, 3 DNQ, 4 DNS, 5 DQ"),
            def("Place", Ty::I32),
            def("PlaceClass", Ty::I32),
            def("LapDistance", Ty::F32).unit("m"),
            def("LapDistanceFraction", Ty::F32),
            def("Position", v("m")),
            def("TrackSector", Ty::I32).desc("1-3, 0 unknown"),
            def("CompletedLaps", Ty::I32),
            def("CurrentLapValid", Ty::I32),
            def("LapTimeCurrentSelf", Ty::F32).unit("s"),
            def("SectorTimeCurrentSelf", s("s")).desc("cumulative"),
            def("SectorTimePreviousSelf", s("s")).desc("cumulative"),
            def("SectorTimeBestSelf", s("s")).desc("cumulative"),
            def("TimeDeltaFront", Ty::F32).unit("s"),
            def("TimeDeltaBehind", Ty::F32).unit("s"),
            def("PitStopStatus", Ty::I32)
                .desc("-1 none, 0 two tyres unserved, 1 four tyres unserved, 2 served"),
            def("InPitlane", Ty::I32),
            def("NumPitstops", Ty::I32),
            def("Penalties", Ty::Struct(&PENALTIES)),
            def("CarSpeed", Ty::F32).unit("m/s"),
            def("TireTypeFront", Ty::I32),
            def("TireTypeRear", Ty::I32),
            def("TireSubtypeFront", Ty::I32),
            def("TireSubtypeRear", Ty::I32),
            def("BasePenaltyWeight", Ty::F32).unit("kg"),
            def("AidPenaltyWeight", Ty::F32).unit("kg"),
            def("DrsState", Ty::I32),
            def("PtpState", Ty::I32),
            def("VirtualEnergy", Ty::F32),
            def("PenaltyType", Ty::I32).desc(
                "-1 n/a, 0 drive through, 1 stop and go, 2 pit stop, 3 time, 4 slow down, 5 disqualify",
            ),
            def("PenaltyReason", Ty::I32),
            def("EngineState", Ty::I32)
                .desc("0 ignition off, 1 on not running, 2 starter, 3 running"),
            def("Orientation", v("rad")),
            def("Unused1", Ty::F32).hidden(),
            def("Unused2", Ty::F32).hidden(),
            def("Unused3", Ty::F32).hidden(),
        ],
    )
});

/// Everything before the cars, `NumCars` included.
fn head_defs() -> Vec<Def> {
    let s = |u| of("Sectors<f32>", Ty::F32, &SECTORS, u);
    let tf = |u| of("TireData<f32>", Ty::F32, &TIRES, u);
    let v = |u| of("Vector3<f32>", Ty::F32, &XYZ, u);
    vec![
        def("VersionMajor", Ty::I32),
        def("VersionMinor", Ty::I32),
        def("AllDriversOffset", Ty::I32).unit("B"),
        def("DriverDataSize", Ty::I32).unit("B"),
        def("GameMode", Ty::I32),
        def("GamePaused", Ty::I32),
        def("GameInMenus", Ty::I32),
        def("GameInReplay", Ty::I32),
        def("GameUsingVr", Ty::I32),
        def("GamePlayerInGarage", Ty::I32),
        def("Player", Ty::Struct(&PLAYER)),
        def("TrackName", Ty::Str(64)),
        def("LayoutName", Ty::Str(64)),
        def("TrackId", Ty::I32),
        def("LayoutId", Ty::I32),
        def("LayoutLength", Ty::F32).unit("m"),
        def("SectorStartFactors", s("")),
        def("RaceSessionLaps", of("RaceDuration<i32>", Ty::I32, &["Race1", "Race2", "Race3"], "")),
        def("RaceSessionMinutes", of("RaceDuration<i32>", Ty::I32, &["Race1", "Race2", "Race3"], "min")),
        def("EventIndex", Ty::I32),
        def("SessionType", Ty::I32).desc("0 practice, 1 qualify, 2 race, 3 warmup"),
        def("SessionIteration", Ty::I32),
        def("SessionLengthFormat", Ty::I32).desc("0 time, 1 laps, 2 time and a lap"),
        def("SessionPitSpeedLimit", Ty::F32).unit("m/s"),
        def("SessionPhase", Ty::I32).desc(
            "1 garage, 2 gridwalk, 3 formation, 4 countdown, 5 green, 6 checkered, 7 terminated",
        ),
        def("StartLights", Ty::I32).desc("0 off, 1-5 red, 6 green"),
        def("TireWearActive", Ty::I32),
        def("FuelUseActive", Ty::I32),
        def("NumberOfLaps", Ty::I32),
        def("SessionTimeDuration", Ty::F32).unit("s"),
        def("SessionTimeRemaining", Ty::F32).unit("s"),
        def("MaxIncidentPoints", Ty::I32),
        def("EventUnused1", Ty::F32).hidden(),
        def("EventUnused2", Ty::F32).hidden(),
        def("PitWindowStatus", Ty::I32)
            .desc("0 disabled, 1 closed, 2 open, 3 stopped, 4 completed"),
        def("PitWindowStart", Ty::I32).desc("minute or lap"),
        def("PitWindowEnd", Ty::I32).desc("minute or lap"),
        def("InPitlane", Ty::I32),
        def("PitMenuSelection", Ty::I32),
        def("PitMenuState", Ty::Struct(&PIT_MENU_STATE)),
        def("PitState", Ty::I32)
            .desc("0 none, 1 requested, 2 entered, 3 stopped, 4 exiting"),
        def("PitTotalDuration", Ty::F32).unit("s"),
        def("PitElapsedTime", Ty::F32).unit("s"),
        def("PitAction", Ty::I32).desc("bits: 2 penalty, 4 driver, 8 fuel, 16/32 tyres, 64 body, 128/256 wings, 512 suspension"),
        def("NumPitstopsPerformed", Ty::I32),
        def("PitMinDurationTotal", Ty::F32).unit("s"),
        def("PitMinDurationLeft", Ty::F32).unit("s"),
        def("Flags", Ty::Struct(&FLAGS)),
        def("Position", Ty::I32),
        def("PositionClass", Ty::I32),
        def("FinishStatus", Ty::I32),
        def("CutTrackWarnings", Ty::I32),
        def("Penalties", Ty::Struct(&PENALTIES)),
        def("NumPenalties", Ty::I32),
        def("CompletedLaps", Ty::I32),
        def("CurrentLapValid", Ty::I32),
        def("TrackSector", Ty::I32),
        def("LapDistance", Ty::F32).unit("m"),
        def("LapDistanceFraction", Ty::F32),
        def("LapTimeBestLeader", Ty::F32).unit("s"),
        def("LapTimeBestLeaderClass", Ty::F32).unit("s"),
        def("SectorTimesSessionBestLap", s("s")),
        def("LapTimeBestSelf", Ty::F32).unit("s"),
        def("SectorTimesBestSelf", s("s")),
        def("LapTimePreviousSelf", Ty::F32).unit("s"),
        def("SectorTimesPreviousSelf", s("s")),
        def("LapTimeCurrentSelf", Ty::F32).unit("s"),
        def("SectorTimesCurrentSelf", s("s")),
        def("LapTimeDeltaLeader", Ty::F32).unit("s"),
        def("LapTimeDeltaLeaderClass", Ty::F32).unit("s"),
        def("TimeDeltaFront", Ty::F32).unit("s"),
        def("TimeDeltaBehind", Ty::F32).unit("s"),
        def("TimeDeltaBestSelf", Ty::F32).unit("s").desc("-1000 n/a"),
        def("BestIndividualSectorTimeSelf", s("s")),
        def("BestIndividualSectorTimeLeader", s("s")),
        def("BestIndividualSectorTimeLeaderClass", s("s")),
        def("IncidentPoints", Ty::I32),
        def("LapValidState", Ty::I32)
            .desc("0 valid, 1 this lap invalid, 2 this and next invalid"),
        def("PrevLapValid", Ty::I32),
        def("DischargeRate", Ty::F32),
        def("BrakeRegen", Ty::F32),
        def("Unused1", Ty::F32).hidden(),
        def("VehicleInfo", Ty::Struct(&DRIVER_INFO)),
        def("PlayerName", Ty::Str(64)),
        def("ControlType", Ty::I32).desc("0 player, 1 AI, 2 remote, 3 replay"),
        def("CarSpeed", Ty::F32).unit("m/s"),
        def("EngineRps", Ty::F32).unit("rad/s"),
        def("MaxEngineRps", Ty::F32).unit("rad/s"),
        def("UpshiftRps", Ty::F32).unit("rad/s"),
        def("Gear", Ty::I32).desc("-2 n/a, -1 reverse, 0 neutral"),
        def("NumGears", Ty::I32),
        def("CarCgLocation", v("m")),
        def("CarOrientation", of("Orientation<f32>", Ty::F32, &["Pitch", "Yaw", "Roll"], "rad")),
        def("LocalAcceleration", v("m/s²")),
        def("TotalMass", Ty::F32).unit("kg"),
        def("FuelLeft", Ty::F32).unit("L"),
        def("FuelCapacity", Ty::F32).unit("L"),
        def("FuelPerLap", Ty::F32).unit("L"),
        def("VirtualEnergyLeft", Ty::F32).unit("MJ"),
        def("VirtualEnergyCapacity", Ty::F32).unit("MJ"),
        def("VirtualEnergyPerLap", Ty::F32).unit("MJ"),
        def("EngineWaterTemp", Ty::F32).unit("°C"),
        def("EngineOilTemp", Ty::F32).unit("°C"),
        def("FuelPressure", Ty::F32).unit("kPa"),
        def("EngineOilPressure", Ty::F32).unit("kPa"),
        def("TurboPressure", Ty::F32).unit("bar"),
        def("Throttle", Ty::F32),
        def("ThrottleRaw", Ty::F32),
        def("Brake", Ty::F32),
        def("BrakeRaw", Ty::F32),
        def("Clutch", Ty::F32),
        def("ClutchRaw", Ty::F32),
        def("SteerInputRaw", Ty::F32).desc("-1 .. 1"),
        def("SteerLockDegrees", Ty::I32).unit("°"),
        def("SteerWheelRangeDegrees", Ty::I32).unit("°"),
        def("AidSettings", Ty::Struct(&AID_SETTINGS)),
        def("Drs", Ty::Struct(&DRS)),
        def("PitLimiter", Ty::I32),
        def("PushToPass", Ty::Struct(&PUSH_TO_PASS)),
        def("BrakeBias", Ty::F32).desc("share to the rear, 0.3 = 30 %"),
        def("DrsNumActivationsTotal", Ty::I32),
        def("PtPNumActivationsTotal", Ty::I32),
        def("BatterySoC", Ty::F32).unit("%"),
        def("WaterLeft", Ty::F32).unit("L"),
        def("AbsSetting", Ty::I32),
        def("HeadLights", Ty::I32),
        def("SteerWheelMaxRotation", Ty::I32).unit("°"),
        def("TireType", Ty::I32),
        def("TireRps", tf("rad/s")),
        def("TireSpeed", tf("m/s")),
        def("TireGrip", tf("")),
        def("TireWear", tf("")).desc("1 new .. 0"),
        def("TireFlatspot", Ty::Struct(&TIRE_I32)),
        def("TirePressure", tf("kPa")),
        def("TireDirt", tf("")),
        def("TireTemp", Ty::Struct(&TIRE_TEMPS)),
        def("TireTypeFront", Ty::I32).desc("0 option, 1 prime"),
        def("TireTypeRear", Ty::I32).desc("0 option, 1 prime"),
        def("TireSubtypeFront", Ty::I32)
            .desc("0 primary, 1 alternate, 2 soft, 3 medium, 4 hard"),
        def("TireSubtypeRear", Ty::I32)
            .desc("0 primary, 1 alternate, 2 soft, 3 medium, 4 hard"),
        def("BrakeTemp", Ty::Struct(&BRAKE_TEMPS)),
        def("BrakePressure", tf("kN")),
        def("TractionControlSetting", Ty::I32),
        def("EngineMapSetting", Ty::I32),
        def("EngineBrakeSetting", Ty::I32),
        def("TractionControlPercent", Ty::F32).unit("%"),
        def("TireOnMtrl", Ty::Struct(&TIRE_I32))
            .desc("1 tarmac, 2 grass, 3 dirt, 4 gravel, 5 rumble, 6 concrete"),
        def("TireLoad", tf("N")),
        def("CarDamage", Ty::Struct(&CAR_DAMAGE)),
        def("NumCars", Ty::I32),
    ]
}

static HEAD_DEFS: LazyLock<Vec<Def>> = LazyLock::new(head_defs);

/// The top of the struct, up to and with `NumCars`.
pub static HEAD: LazyLock<Layout> = LazyLock::new(|| Layout::new("r3e_shared", 1, &HEAD_DEFS));

/// The whole struct: the head and the cars.
pub static SHARED: LazyLock<Layout> = LazyLock::new(|| {
    let mut defs = HEAD_DEFS.clone();
    defs.push(def("DriverData", Ty::Struct(&DRIVER)).n(MAX_CARS));
    Layout::new("r3e_shared", 1, &defs)
});

/// Where the tick counter is, for the check around a copy.
pub fn ticks_offset() -> usize {
    HEAD.locate("Player.GameSimulationTicks", u32::MAX)
        .map_or(44, |(_, at)| at)
}

/// What a copy of the memory is.
#[derive(Debug)]
pub enum Parsed<'a> {
    /// Not filled in yet.
    Empty,
    /// A struct this table cannot read.
    Unknown(String),
    Ok(Snapshot<'a>),
}

/// One copy of the shared memory, read through the table.
#[derive(Debug, Clone, Copy)]
pub struct Snapshot<'a> {
    pub head: View<'a>,
    bytes: &'a [u8],
    drivers_at: usize,
    stride: usize,
    pub minor: i64,
}

impl<'a> Snapshot<'a> {
    pub fn parse(bytes: &'a [u8]) -> Parsed<'a> {
        let head = View::new(&HEAD, bytes);
        let major = head.i64("VersionMajor").unwrap_or(0);
        let minor = head.i64("VersionMinor").unwrap_or(0);
        let offset = head.i64("AllDriversOffset").unwrap_or(0);
        let size = head.i64("DriverDataSize").unwrap_or(0);
        if major == 0 || offset <= 0 || size <= 0 {
            return Parsed::Empty;
        }
        if major != VERSION_MAJOR {
            return Parsed::Unknown(format!(
                "RaceRoom shared memory version {major}.{minor} is not supported \
                 (this build reads {VERSION_MAJOR}.x)"
            ));
        }
        let ours = HEAD.size - 4;
        if usize::try_from(offset).ok() != Some(ours) {
            return Parsed::Unknown(format!(
                "RaceRoom shared memory {major}.{minor} puts NumCars at {offset}, \
                 this build expects {ours} (version {VERSION_MAJOR}.{VERSION_MINOR})"
            ));
        }
        let stride = usize::try_from(size).unwrap_or(0);
        Parsed::Ok(Self {
            head: head.with_version(u32::try_from(minor).unwrap_or(0)),
            bytes,
            drivers_at: ours + 4,
            stride,
            minor,
        })
    }

    /// Cars the game lists, at most 128.
    pub fn num_cars(&self) -> usize {
        self.head
            .i64("NumCars")
            .and_then(|n| usize::try_from(n).ok())
            .map_or(0, |n| n.min(MAX_CARS))
    }

    /// `DriverData[i]`: the game's bytes for it, cut to what this table
    /// knows (fields past the game's `DriverDataSize` read as missing).
    pub fn driver(&self, i: usize) -> Option<View<'a>> {
        if i >= MAX_CARS {
            return None;
        }
        let start = self.drivers_at + i * self.stride;
        let len = self.stride.min(DRIVER.size);
        let b = self.bytes.get(start..start + len)?;
        Some(View::new(&DRIVER, b).with_version(self.head.version))
    }
}

#[cfg(test)]
pub mod testutil {
    use vr_core::layout::Writer;

    use super::*;

    /// A shared memory image of the current version, with every "not
    /// available" field at -1 like the game leaves them.
    pub fn image() -> Writer<'static> {
        let mut w = Writer::new(&SHARED);
        w.set("VersionMajor", VERSION_MAJOR as f64)
            .set("VersionMinor", VERSION_MINOR as f64)
            .set("AllDriversOffset", (HEAD.size - 4) as f64)
            .set("DriverDataSize", DRIVER.size as f64);
        for f in [
            "SessionTimeDuration",
            "SessionTimeRemaining",
            "LapTimeBestSelf",
            "LapTimePreviousSelf",
            "LapTimeCurrentSelf",
            "FuelPerLap",
            "BrakeBias",
            "BatterySoC",
            "TurboPressure",
        ] {
            w.set(f, -1.0);
        }
        for f in [
            "PitWindowStatus",
            "PitWindowStart",
            "PitWindowEnd",
            "PitState",
            "PitAction",
            "NumberOfLaps",
            "MaxIncidentPoints",
            "IncidentPoints",
            "TractionControlSetting",
            "EngineMapSetting",
            "EngineBrakeSetting",
            "AbsSetting",
            "PitLimiter",
            "PushToPass.Available",
            "Drs.Equipped",
            "PtPNumActivationsTotal",
            "DrsNumActivationsTotal",
            "TireTypeFront",
            "TireTypeRear",
            "TireSubtypeFront",
            "TireSubtypeRear",
            "Flags.BlackAndWhite",
            "StartLights",
            "EventIndex",
        ] {
            w.set(f, -1.0);
        }
        for p in [
            "DriveThrough",
            "StopAndGo",
            "PitStop",
            "TimeDeduction",
            "SlowDown",
        ] {
            w.set(&format!("Penalties.{p}"), -1.0);
        }
        w.set("TimeDeltaBestSelf", -1000.0);
        for p in ["Engine", "Transmission", "Aerodynamics", "Suspension"] {
            w.set(&format!("CarDamage.{p}"), -1.0);
        }
        for i in 0..MAX_CARS {
            clear_driver(&mut w, i);
        }
        w
    }

    /// One car slot as the game leaves an unused one.
    pub fn clear_driver(w: &mut Writer<'_>, i: usize) {
        let d = |f: &str| format!("DriverData[{i}].{f}");
        for f in [
            "DriverInfo.SlotId",
            "DriverInfo.CarNumber",
            "DriverInfo.ClassId",
        ] {
            w.set(&d(f), -1.0);
        }
        for f in [
            "TimeDeltaFront",
            "TimeDeltaBehind",
            "LapTimeCurrentSelf",
            "PitStopStatus",
            "TireTypeFront",
            "TireTypeRear",
            "TireSubtypeFront",
            "TireSubtypeRear",
            "DrsState",
            "PtpState",
            "PenaltyType",
            "PenaltyReason",
            "EngineState",
        ] {
            w.set(&d(f), -1.0);
        }
        for s in ["Current", "Previous", "Best"] {
            for k in 1..=3 {
                w.set(&d(&format!("SectorTime{s}Self.Sector{k}")), -1.0);
            }
        }
        for p in [
            "DriveThrough",
            "StopAndGo",
            "PitStop",
            "TimeDeduction",
            "SlowDown",
        ] {
            w.set(&d(&format!("Penalties.{p}")), -1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(l: &Layout, path: &str) -> usize {
        l.locate(path, u32::MAX).unwrap().1
    }

    #[test]
    fn sizes_match_r3e_h() {
        // Summed by hand from RaceRoomData.cs (Pack = 1), version 3.5.
        assert_eq!(PLAYER.size, 560);
        assert_eq!(FLAGS.size, 56);
        assert_eq!(DRIVER_INFO.size, 128);
        assert_eq!(TIRE_TEMP_INFO.size, 24);
        assert_eq!(DRIVER.size, 328);
        assert_eq!(HEAD.size, 2012);
        assert_eq!(SHARED.size, 2012 + 128 * 328);
        assert_eq!(SHARED.size, 43_996);
        assert_eq!(HEAD.align, 1, "pack(1): no padding anywhere");
    }

    #[test]
    fn key_offsets_match_r3e_h() {
        for (path, want) in [
            ("VersionMajor", 0),
            ("AllDriversOffset", 8),
            ("GamePaused", 20),
            ("Player", 40),
            ("Player.GameSimulationTicks", 44),
            ("Player.GameSimulationTime", 48),
            ("Player.LocalAngularVelocity.Y", 40 + 16 + 9 * 24 + 8),
            ("TrackName", 600),
            ("LayoutLength", 736),
            ("SectorStartFactors.Sector2", 744),
            ("SessionType", 780),
            ("SessionPhase", 796),
            ("SessionTimeRemaining", 820),
            ("PitWindowStatus", 836),
            ("PitMenuState.Fuel", 856 + 12),
            ("PitState", 904),
            ("Flags", 932),
            ("Flags.SectorYellow.Sector3", 932 + 24),
            ("Flags.BlackAndWhite", 984),
            ("Position", 988),
            ("Penalties.SlowDown", 1004 + 16),
            ("CompletedLaps", 1028),
            ("LapTimeBestSelf", 1068),
            ("TimeDeltaBestSelf", 1132),
            ("IncidentPoints", 1172),
            ("VehicleInfo", 1196),
            ("VehicleInfo.SlotId", 1196 + 64 + 28),
            ("PlayerName", 1324),
            ("CarSpeed", 1392),
            ("Gear", 1408),
            ("FuelLeft", 1456),
            ("ThrottleRaw", 1504),
            ("SteerInputRaw", 1524),
            ("AidSettings", 1536),
            ("Drs", 1556),
            ("PitLimiter", 1572),
            ("BrakeBias", 1596),
            ("TireType", 1628),
            ("TireWear.FrontLeft", 1680),
            ("TirePressure.FrontLeft", 1712),
            ("TireTemp.FrontRight.CurrentTemp.Right", 1744 + 24 + 8),
            ("BrakeTemp.FrontLeft.CurrentTemp", 1856),
            ("TractionControlSetting", 1936),
            ("TireLoad.RearRight", 1968 + 12),
            ("CarDamage.Engine", 1984),
            ("NumCars", 2008),
            ("DriverData", 2012),
            ("DriverData[1].DriverInfo.Name", 2012 + 328),
            ("DriverData[127].Orientation.Z", 2012 + 127 * 328 + 304 + 8),
        ] {
            assert_eq!(at(&SHARED, path), want, "{path}");
        }
        for (path, want) in [
            ("FinishStatus", 128),
            ("Place", 132),
            ("LapDistanceFraction", 144),
            ("TrackSector", 160),
            ("SectorTimeCurrentSelf.Sector1", 176),
            ("SectorTimeBestSelf.Sector3", 208),
            ("TimeDeltaFront", 212),
            ("InPitlane", 224),
            ("Penalties.DriveThrough", 232),
            ("CarSpeed", 252),
            ("PenaltyType", 292),
            ("EngineState", 300),
            ("Orientation", 304),
        ] {
            assert_eq!(at(&DRIVER, path), want, "{path}");
        }
        assert_eq!(ticks_offset(), 44);
    }

    #[test]
    fn parses_the_header() {
        let w = testutil::image();
        let Parsed::Ok(s) = Snapshot::parse(&w.bytes) else {
            panic!("not parsed")
        };
        assert_eq!(s.minor, VERSION_MINOR);
        assert_eq!(s.head.version, 5);
        assert_eq!(s.num_cars(), 0);
        assert!(s.driver(127).is_some());
        assert!(s.driver(128).is_none());

        assert!(matches!(Snapshot::parse(&[0; 16]), Parsed::Empty));
        assert!(matches!(Snapshot::parse(&[]), Parsed::Empty));
        // Any one of the version, the offset and the size unset: not
        // written yet.
        for (field, v) in [
            ("VersionMajor", 0.0),
            ("AllDriversOffset", 0.0),
            ("DriverDataSize", 0.0),
            ("DriverDataSize", -1.0),
        ] {
            let mut w = testutil::image();
            w.set(field, v);
            assert!(
                matches!(Snapshot::parse(&w.bytes), Parsed::Empty),
                "{field} {v}"
            );
        }
        let mut w = testutil::image();
        w.set("VersionMajor", 2.0);
        let Parsed::Unknown(m) = Snapshot::parse(&w.bytes) else {
            panic!("read v2")
        };
        assert!(m.contains("2.5"), "{m}");
        let mut w = testutil::image();
        w.set("AllDriversOffset", 2000.0);
        let Parsed::Unknown(m) = Snapshot::parse(&w.bytes) else {
            panic!("read a moved layout")
        };
        assert!(m.contains("2000") && m.contains("2008"), "{m}");
    }

    #[test]
    fn cars_use_the_games_stride() {
        let mut w = testutil::image();
        w.set("NumCars", 300.0);
        // A game whose DriverData is 20 bytes shorter: its last fields go.
        w.set("DriverDataSize", 308.0);
        let place = 2012 + 308 + 132;
        w.bytes[place..place + 4].copy_from_slice(&7i32.to_le_bytes());
        let Parsed::Ok(s) = Snapshot::parse(&w.bytes) else {
            panic!()
        };
        assert_eq!(s.num_cars(), MAX_CARS);
        let d1 = s.driver(1).unwrap();
        assert_eq!(d1.bytes.len(), 308);
        assert_eq!(d1.i64("Place"), Some(7));
        assert!(!d1.has("Orientation.Y"), "past the game's struct");
        assert!(d1.has("EngineState"));
    }
}
