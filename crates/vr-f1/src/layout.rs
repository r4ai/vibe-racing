//! The byte layouts of the F1 25 UDP packets (packet format 2025).
//!
//! Each layout lists the fields in the order of the C struct of the game's
//! "Data Output from F1 25" specification, without the `m_` prefix. The
//! structs are packed: no padding anywhere. Little-endian throughout.

use std::sync::LazyLock;

use serde_json::{Value, json};
use vr_core::Channel;

/// The packet format this adapter reads.
pub const FORMAT: u16 = 2025;
/// Every per-car array has this many slots.
pub const CARS: usize = 22;

#[derive(Debug, Clone, Copy)]
pub enum Kind {
    U8,
    I8,
    U16,
    I16,
    U32,
    U64,
    F32,
    F64,
    /// UTF-8 text of this many bytes, NUL-terminated if shorter.
    Text(usize),
    /// A nested struct.
    Struct(&'static Layout),
}

impl Kind {
    fn size(self) -> usize {
        match self {
            Self::U8 | Self::I8 => 1,
            Self::U16 | Self::I16 => 2,
            Self::U32 | Self::F32 => 4,
            Self::U64 | Self::F64 => 8,
            Self::Text(n) => n,
            Self::Struct(l) => l.size,
        }
    }
}

#[derive(Debug)]
pub struct Field {
    pub name: &'static str,
    pub kind: Kind,
    /// 1 for a single value, else the length of the array.
    pub count: usize,
    pub offset: usize,
}

#[derive(Debug)]
pub struct Layout {
    pub fields: Vec<Field>,
    pub size: usize,
}

impl Layout {
    fn new(spec: &[(&'static str, Kind, usize)]) -> Self {
        let mut offset = 0;
        let fields = spec
            .iter()
            .map(|&(name, kind, count)| {
                let f = Field {
                    name,
                    kind,
                    count,
                    offset,
                };
                offset += kind.size() * count;
                f
            })
            .collect();
        Self {
            fields,
            size: offset,
        }
    }

    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.name == name)
    }
}

use Kind::*;

pub static HEADER: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(&[
        ("packetFormat", U16, 1),
        ("gameYear", U8, 1),
        ("gameMajorVersion", U8, 1),
        ("gameMinorVersion", U8, 1),
        ("packetVersion", U8, 1),
        ("packetId", U8, 1),
        ("sessionUID", U64, 1),
        ("sessionTime", F32, 1),
        ("frameIdentifier", U32, 1),
        ("overallFrameIdentifier", U32, 1),
        ("playerCarIndex", U8, 1),
        ("secondaryPlayerCarIndex", U8, 1),
    ])
});

static MARSHAL_ZONE: LazyLock<Layout> =
    LazyLock::new(|| Layout::new(&[("zoneStart", F32, 1), ("zoneFlag", I8, 1)]));

static FORECAST: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(&[
        ("sessionType", U8, 1),
        ("timeOffset", U8, 1),
        ("weather", U8, 1),
        ("trackTemperature", I8, 1),
        ("trackTemperatureChange", I8, 1),
        ("airTemperature", I8, 1),
        ("airTemperatureChange", I8, 1),
        ("rainPercentage", U8, 1),
    ])
});

/// Packet 1, twice a second.
pub static SESSION: LazyLock<Layout> = LazyLock::new(|| {
    let mut spec = vec![
        ("weather", U8, 1),
        ("trackTemperature", I8, 1),
        ("airTemperature", I8, 1),
        ("totalLaps", U8, 1),
        ("trackLength", U16, 1),
        ("sessionType", U8, 1),
        ("trackId", I8, 1),
        ("formula", U8, 1),
        ("sessionTimeLeft", U16, 1),
        ("sessionDuration", U16, 1),
        ("pitSpeedLimit", U8, 1),
        ("gamePaused", U8, 1),
        ("isSpectating", U8, 1),
        ("spectatorCarIndex", U8, 1),
        ("sliProNativeSupport", U8, 1),
        ("numMarshalZones", U8, 1),
        ("marshalZones", Struct(&MARSHAL_ZONE), 21),
        ("safetyCarStatus", U8, 1),
        ("networkGame", U8, 1),
        ("numWeatherForecastSamples", U8, 1),
        ("weatherForecastSamples", Struct(&FORECAST), 64),
        ("forecastAccuracy", U8, 1),
        ("aiDifficulty", U8, 1),
        ("seasonLinkIdentifier", U32, 1),
        ("weekendLinkIdentifier", U32, 1),
        ("sessionLinkIdentifier", U32, 1),
        ("pitStopWindowIdealLap", U8, 1),
        ("pitStopWindowLatestLap", U8, 1),
        ("pitStopRejoinPosition", U8, 1),
    ];
    for name in [
        "steeringAssist",
        "brakingAssist",
        "gearboxAssist",
        "pitAssist",
        "pitReleaseAssist",
        "ERSAssist",
        "DRSAssist",
        "dynamicRacingLine",
        "dynamicRacingLineType",
        "gameMode",
        "ruleSet",
    ] {
        spec.push((name, U8, 1));
    }
    spec.push(("timeOfDay", U32, 1));
    for name in [
        "sessionLength",
        "speedUnitsLeadPlayer",
        "temperatureUnitsLeadPlayer",
        "speedUnitsSecondaryPlayer",
        "temperatureUnitsSecondaryPlayer",
        "numSafetyCarPeriods",
        "numVirtualSafetyCarPeriods",
        "numRedFlagPeriods",
        "equalCarPerformance",
        "recoveryMode",
        "flashbackLimit",
        "surfaceType",
        "lowFuelMode",
        "raceStarts",
        "tyreTemperature",
        "pitLaneTyreSim",
        "carDamage",
        "carDamageRate",
        "collisions",
        "collisionsOffForFirstLapOnly",
        "mpUnsafePitRelease",
        "mpOffForGriefing",
        "cornerCuttingStringency",
        "parcFermeRules",
        "pitStopExperience",
        "safetyCar",
        "safetyCarExperience",
        "formationLap",
        "formationLapExperience",
        "redFlags",
        "affectsLicenceLevelSolo",
        "affectsLicenceLevelMP",
        "numSessionsInWeekend",
    ] {
        spec.push((name, U8, 1));
    }
    spec.extend([
        ("weekendStructure", U8, 12),
        ("sector2LapDistanceStart", F32, 1),
        ("sector3LapDistanceStart", F32, 1),
    ]);
    Layout::new(&spec)
});

pub static LAP: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(&[
        ("lastLapTimeInMS", U32, 1),
        ("currentLapTimeInMS", U32, 1),
        ("sector1TimeMSPart", U16, 1),
        ("sector1TimeMinutesPart", U8, 1),
        ("sector2TimeMSPart", U16, 1),
        ("sector2TimeMinutesPart", U8, 1),
        ("deltaToCarInFrontMSPart", U16, 1),
        ("deltaToCarInFrontMinutesPart", U8, 1),
        ("deltaToRaceLeaderMSPart", U16, 1),
        ("deltaToRaceLeaderMinutesPart", U8, 1),
        ("lapDistance", F32, 1),
        ("totalDistance", F32, 1),
        ("safetyCarDelta", F32, 1),
        ("carPosition", U8, 1),
        ("currentLapNum", U8, 1),
        ("pitStatus", U8, 1),
        ("numPitStops", U8, 1),
        ("sector", U8, 1),
        ("currentLapInvalid", U8, 1),
        ("penalties", U8, 1),
        ("totalWarnings", U8, 1),
        ("cornerCuttingWarnings", U8, 1),
        ("numUnservedDriveThroughPens", U8, 1),
        ("numUnservedStopGoPens", U8, 1),
        ("gridPosition", U8, 1),
        ("driverStatus", U8, 1),
        ("resultStatus", U8, 1),
        ("pitLaneTimerActive", U8, 1),
        ("pitLaneTimeInLaneInMS", U16, 1),
        ("pitStopTimerInMS", U16, 1),
        ("pitStopShouldServePen", U8, 1),
        ("speedTrapFastestSpeed", F32, 1),
        ("speedTrapFastestLap", U8, 1),
    ])
});

/// Packet 2, at the rate set in the game's menu.
pub static LAP_DATA: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(&[
        ("lapData", Struct(&LAP), CARS),
        ("timeTrialPBCarIdx", U8, 1),
        ("timeTrialRivalCarIdx", U8, 1),
    ])
});

/// Packet 3: a four-letter code and the details, read by hand per code.
pub static EVENT: LazyLock<Layout> =
    LazyLock::new(|| Layout::new(&[("eventStringCode", Text(4), 1), ("eventDetails", U8, 12)]));

static LIVERY: LazyLock<Layout> =
    LazyLock::new(|| Layout::new(&[("red", U8, 1), ("green", U8, 1), ("blue", U8, 1)]));

pub static PARTICIPANT: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(&[
        ("aiControlled", U8, 1),
        ("driverId", U8, 1),
        ("networkId", U8, 1),
        ("teamId", U8, 1),
        ("myTeam", U8, 1),
        ("raceNumber", U8, 1),
        ("nationality", U8, 1),
        ("name", Text(32), 1),
        ("yourTelemetry", U8, 1),
        ("showOnlineNames", U8, 1),
        ("techLevel", U16, 1),
        ("platform", U8, 1),
        ("numColours", U8, 1),
        ("liveryColours", Struct(&LIVERY), 4),
    ])
});

/// Packet 4, every 5 seconds.
pub static PARTICIPANTS: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(&[
        ("numActiveCars", U8, 1),
        ("participants", Struct(&PARTICIPANT), CARS),
    ])
});

pub static SETUP: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(&[
        ("frontWing", U8, 1),
        ("rearWing", U8, 1),
        ("onThrottle", U8, 1),
        ("offThrottle", U8, 1),
        ("frontCamber", F32, 1),
        ("rearCamber", F32, 1),
        ("frontToe", F32, 1),
        ("rearToe", F32, 1),
        ("frontSuspension", U8, 1),
        ("rearSuspension", U8, 1),
        ("frontAntiRollBar", U8, 1),
        ("rearAntiRollBar", U8, 1),
        ("frontSuspensionHeight", U8, 1),
        ("rearSuspensionHeight", U8, 1),
        ("brakePressure", U8, 1),
        ("brakeBias", U8, 1),
        ("engineBraking", U8, 1),
        ("rearLeftTyrePressure", F32, 1),
        ("rearRightTyrePressure", F32, 1),
        ("frontLeftTyrePressure", F32, 1),
        ("frontRightTyrePressure", F32, 1),
        ("ballast", U8, 1),
        ("fuelLoad", F32, 1),
    ])
});

/// Packet 5, twice a second.
pub static CAR_SETUPS: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(&[
        ("carSetupData", Struct(&SETUP), CARS),
        ("nextFrontWingValue", F32, 1),
    ])
});

pub static TELEMETRY: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(&[
        ("speed", U16, 1),
        ("throttle", F32, 1),
        ("steer", F32, 1),
        ("brake", F32, 1),
        ("clutch", U8, 1),
        ("gear", I8, 1),
        ("engineRPM", U16, 1),
        ("drs", U8, 1),
        ("revLightsPercent", U8, 1),
        ("revLightsBitValue", U16, 1),
        ("brakesTemperature", U16, 4),
        ("tyresSurfaceTemperature", U8, 4),
        ("tyresInnerTemperature", U8, 4),
        ("engineTemperature", U16, 1),
        ("tyresPressure", F32, 4),
        ("surfaceType", U8, 4),
    ])
});

/// Packet 6, at the rate set in the game's menu.
pub static CAR_TELEMETRY: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(&[
        ("carTelemetryData", Struct(&TELEMETRY), CARS),
        ("mfdPanelIndex", U8, 1),
        ("mfdPanelIndexSecondaryPlayer", U8, 1),
        ("suggestedGear", I8, 1),
    ])
});

pub static STATUS: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(&[
        ("tractionControl", U8, 1),
        ("antiLockBrakes", U8, 1),
        ("fuelMix", U8, 1),
        ("frontBrakeBias", U8, 1),
        ("pitLimiterStatus", U8, 1),
        ("fuelInTank", F32, 1),
        ("fuelCapacity", F32, 1),
        ("fuelRemainingLaps", F32, 1),
        ("maxRPM", U16, 1),
        ("idleRPM", U16, 1),
        ("maxGears", U8, 1),
        ("drsAllowed", U8, 1),
        ("drsActivationDistance", U16, 1),
        ("actualTyreCompound", U8, 1),
        ("visualTyreCompound", U8, 1),
        ("tyresAgeLaps", U8, 1),
        ("vehicleFIAFlags", I8, 1),
        ("enginePowerICE", F32, 1),
        ("enginePowerMGUK", F32, 1),
        ("ersStoreEnergy", F32, 1),
        ("ersDeployMode", U8, 1),
        ("ersHarvestedThisLapMGUK", F32, 1),
        ("ersHarvestedThisLapMGUH", F32, 1),
        ("ersDeployedThisLap", F32, 1),
        ("networkPaused", U8, 1),
    ])
});

/// Packet 7, at the rate set in the game's menu.
pub static CAR_STATUS: LazyLock<Layout> =
    LazyLock::new(|| Layout::new(&[("carStatusData", Struct(&STATUS), CARS)]));

pub static DAMAGE: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(&[
        ("tyresWear", F32, 4),
        ("tyresDamage", U8, 4),
        ("brakesDamage", U8, 4),
        ("tyreBlisters", U8, 4),
        ("frontLeftWingDamage", U8, 1),
        ("frontRightWingDamage", U8, 1),
        ("rearWingDamage", U8, 1),
        ("floorDamage", U8, 1),
        ("diffuserDamage", U8, 1),
        ("sidepodDamage", U8, 1),
        ("drsFault", U8, 1),
        ("ersFault", U8, 1),
        ("gearBoxDamage", U8, 1),
        ("engineDamage", U8, 1),
        ("engineMGUHWear", U8, 1),
        ("engineESWear", U8, 1),
        ("engineCEWear", U8, 1),
        ("engineICEWear", U8, 1),
        ("engineMGUKWear", U8, 1),
        ("engineTCWear", U8, 1),
        ("engineBlown", U8, 1),
        ("engineSeized", U8, 1),
    ])
});

/// Packet 10, 10 times a second.
pub static CAR_DAMAGE: LazyLock<Layout> =
    LazyLock::new(|| Layout::new(&[("carDamageData", Struct(&DAMAGE), CARS)]));

pub static LAP_HISTORY: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(&[
        ("lapTimeInMS", U32, 1),
        ("sector1TimeMSPart", U16, 1),
        ("sector1TimeMinutesPart", U8, 1),
        ("sector2TimeMSPart", U16, 1),
        ("sector2TimeMinutesPart", U8, 1),
        ("sector3TimeMSPart", U16, 1),
        ("sector3TimeMinutesPart", U8, 1),
        ("lapValidBitFlags", U8, 1),
    ])
});

static STINT: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(&[
        ("endLap", U8, 1),
        ("tyreActualCompound", U8, 1),
        ("tyreVisualCompound", U8, 1),
    ])
});

/// Packet 11, one car at a time, all cars in turn.
pub static SESSION_HISTORY: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(&[
        ("carIdx", U8, 1),
        ("numLaps", U8, 1),
        ("numTyreStints", U8, 1),
        ("bestLapTimeLapNum", U8, 1),
        ("bestSector1LapNum", U8, 1),
        ("bestSector2LapNum", U8, 1),
        ("bestSector3LapNum", U8, 1),
        ("lapHistoryData", Struct(&LAP_HISTORY), 100),
        ("tyreStintsHistoryData", Struct(&STINT), 8),
    ])
});

/// Packet 13, the player's car only, at the menu's rate.
pub static MOTION_EX: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(&[
        ("suspensionPosition", F32, 4),
        ("suspensionVelocity", F32, 4),
        ("suspensionAcceleration", F32, 4),
        ("wheelSpeed", F32, 4),
        ("wheelSlipRatio", F32, 4),
        ("wheelSlipAngle", F32, 4),
        ("wheelLatForce", F32, 4),
        ("wheelLongForce", F32, 4),
        ("heightOfCOGAboveGround", F32, 1),
        ("localVelocityX", F32, 1),
        ("localVelocityY", F32, 1),
        ("localVelocityZ", F32, 1),
        ("angularVelocityX", F32, 1),
        ("angularVelocityY", F32, 1),
        ("angularVelocityZ", F32, 1),
        ("angularAccelerationX", F32, 1),
        ("angularAccelerationY", F32, 1),
        ("angularAccelerationZ", F32, 1),
        ("frontWheelsAngle", F32, 1),
        ("wheelVertForce", F32, 4),
        ("frontAeroHeight", F32, 1),
        ("rearAeroHeight", F32, 1),
        ("frontRollAngle", F32, 1),
        ("rearRollAngle", F32, 1),
        ("chassisYaw", F32, 1),
        ("chassisPitch", F32, 1),
        ("wheelCamber", F32, 4),
        ("wheelCamberGain", F32, 4),
    ])
});

/// Packet ids.
pub mod id {
    pub const MOTION: u8 = 0;
    pub const SESSION: u8 = 1;
    pub const LAP_DATA: u8 = 2;
    pub const EVENT: u8 = 3;
    pub const PARTICIPANTS: u8 = 4;
    pub const CAR_SETUPS: u8 = 5;
    pub const CAR_TELEMETRY: u8 = 6;
    pub const CAR_STATUS: u8 = 7;
    pub const FINAL_CLASSIFICATION: u8 = 8;
    pub const LOBBY_INFO: u8 = 9;
    pub const CAR_DAMAGE: u8 = 10;
    pub const SESSION_HISTORY: u8 = 11;
    pub const TYRE_SETS: u8 = 12;
    pub const MOTION_EX: u8 = 13;
    pub const TIME_TRIAL: u8 = 14;
    pub const LAP_POSITIONS: u8 = 15;
}

/// The body (after the header) of the packets this adapter reads.
pub fn body(packet_id: u8) -> Option<&'static Layout> {
    Some(match packet_id {
        id::SESSION => &SESSION,
        id::LAP_DATA => &LAP_DATA,
        id::EVENT => &EVENT,
        id::PARTICIPANTS => &PARTICIPANTS,
        id::CAR_SETUPS => &CAR_SETUPS,
        id::CAR_TELEMETRY => &CAR_TELEMETRY,
        id::CAR_STATUS => &CAR_STATUS,
        id::CAR_DAMAGE => &CAR_DAMAGE,
        id::SESSION_HISTORY => &SESSION_HISTORY,
        id::MOTION_EX => &MOTION_EX,
        _ => return None,
    })
}

/// A read-only view of one struct's bytes. Reads past the end give `None`.
#[derive(Clone, Copy)]
pub struct View<'a> {
    layout: &'a Layout,
    bytes: &'a [u8],
}

impl<'a> View<'a> {
    pub fn new(layout: &'a Layout, bytes: &'a [u8]) -> Self {
        Self { layout, bytes }
    }

    fn raw(&self, f: &Field, i: usize) -> Option<&'a [u8]> {
        if i >= f.count {
            return None;
        }
        let at = f.offset + i * f.kind.size();
        self.bytes.get(at..at + f.kind.size())
    }

    fn number(&self, f: &Field, i: usize) -> Option<f64> {
        let b = self.raw(f, i)?;
        Some(match f.kind {
            U8 => f64::from(b[0]),
            I8 => f64::from(b[0] as i8),
            U16 => f64::from(u16::from_le_bytes(b.try_into().ok()?)),
            I16 => f64::from(i16::from_le_bytes(b.try_into().ok()?)),
            U32 => f64::from(u32::from_le_bytes(b.try_into().ok()?)),
            U64 => u64::from_le_bytes(b.try_into().ok()?) as f64,
            F32 => f64::from(f32::from_le_bytes(b.try_into().ok()?)),
            F64 => f64::from_le_bytes(b.try_into().ok()?),
            Text(_) | Struct(_) => return None,
        })
        .filter(|v| v.is_finite())
    }

    /// Element `i` of a numeric field.
    pub fn at(&self, name: &str, i: usize) -> Option<f64> {
        self.number(self.layout.field(name)?, i)
    }

    pub fn f64(&self, name: &str) -> Option<f64> {
        self.at(name, 0)
    }

    pub fn u8(&self, name: &str) -> Option<u8> {
        let f = self.layout.field(name)?;
        matches!(f.kind, U8).then_some(())?;
        Some(self.raw(f, 0)?[0])
    }

    pub fn i8(&self, name: &str) -> Option<i8> {
        let f = self.layout.field(name)?;
        matches!(f.kind, I8).then_some(())?;
        Some(self.raw(f, 0)?[0] as i8)
    }

    pub fn u64(&self, name: &str) -> Option<u64> {
        let f = self.layout.field(name)?;
        matches!(f.kind, U64).then_some(())?;
        Some(u64::from_le_bytes(self.raw(f, 0)?.try_into().ok()?))
    }

    pub fn text(&self, name: &str) -> Option<String> {
        let f = self.layout.field(name)?;
        matches!(f.kind, Text(_)).then_some(())?;
        text(self.raw(f, 0)?)
    }

    /// Element `i` of a nested struct array.
    pub fn sub(&self, name: &str, i: usize) -> Option<View<'a>> {
        let f = self.layout.field(name)?;
        let Struct(layout) = f.kind else {
            return None;
        };
        Some(View::new(layout, self.raw(f, i)?))
    }

    /// The raw bytes of a field, all its elements.
    pub fn bytes(&self, name: &str) -> Option<&'a [u8]> {
        let f = self.layout.field(name)?;
        let at = f.offset;
        self.bytes.get(at..at + f.kind.size() * f.count)
    }

    fn value(&self, f: &Field) -> Option<Value> {
        let one = |i: usize| -> Option<Value> {
            match f.kind {
                Text(_) => text(self.raw(f, i)?).map(Value::String),
                Struct(l) => Some(Value::Object(View::new(l, self.raw(f, i)?).object())),
                F32 | F64 => self.number(f, i).map(|v| json!(round_sig(v))),
                _ => self.number(f, i).map(|v| json!(v as i64)),
            }
        };
        if f.count == 1 {
            one(0)
        } else {
            Some(Value::Array(
                (0..f.count)
                    .map(|i| one(i).unwrap_or(Value::Null))
                    .collect(),
            ))
        }
    }

    /// Every field as a channel `prefix.name`; nested structs as objects.
    pub fn channels(&self, prefix: &str) -> Vec<Channel> {
        self.layout
            .fields
            .iter()
            .filter_map(|f| {
                Some(Channel {
                    name: format!("{prefix}.{}", f.name),
                    unit: String::new(),
                    description: String::new(),
                    value: self.value(f)?,
                })
            })
            .collect()
    }

    /// Every field as one JSON object.
    pub fn object(&self) -> serde_json::Map<String, Value> {
        self.layout
            .fields
            .iter()
            .filter_map(|f| Some((f.name.to_string(), self.value(f)?)))
            .collect()
    }
}

fn text(b: &[u8]) -> Option<String> {
    let end = b.iter().position(|c| *c == 0).unwrap_or(b.len());
    let s = String::from_utf8_lossy(&b[..end]).trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// `f32` values printed with the digits they carry, not `0.30000001192`.
fn round_sig(v: f64) -> f64 {
    if v == 0.0 {
        return 0.0;
    }
    let digits = 7 - (v.abs().log10().floor() as i32) - 1;
    let k = 10f64.powi(digits.clamp(0, 15));
    (v * k).round() / k
}

/// Builds packets the way the game writes them: for tests and fake games.
pub struct Writer {
    layout: &'static Layout,
    pub bytes: Vec<u8>,
}

impl Writer {
    pub fn new(layout: &'static Layout) -> Self {
        Self {
            layout,
            bytes: vec![0; layout.size],
        }
    }

    fn field(&self, name: &str) -> &'static Field {
        self.layout
            .field(name)
            .unwrap_or_else(|| panic!("no field {name}"))
    }

    /// Element `i` of a numeric field, in the field's own type.
    pub fn set_at(&mut self, name: &str, i: usize, v: f64) -> &mut Self {
        let f = self.field(name);
        assert!(i < f.count, "{name}[{i}]");
        let at = f.offset + i * f.kind.size();
        let b: Vec<u8> = match f.kind {
            U8 => vec![v as u8],
            I8 => vec![(v as i8) as u8],
            U16 => (v as u16).to_le_bytes().to_vec(),
            I16 => (v as i16).to_le_bytes().to_vec(),
            U32 => (v as u32).to_le_bytes().to_vec(),
            U64 => (v as u64).to_le_bytes().to_vec(),
            F32 => (v as f32).to_le_bytes().to_vec(),
            F64 => v.to_le_bytes().to_vec(),
            Text(_) | Struct(_) => panic!("{name} is not a number"),
        };
        self.bytes[at..at + b.len()].copy_from_slice(&b);
        self
    }

    pub fn set(&mut self, name: &str, v: f64) -> &mut Self {
        self.set_at(name, 0, v)
    }

    pub fn set_all(&mut self, name: &str, v: &[f64]) -> &mut Self {
        for (i, v) in v.iter().enumerate() {
            self.set_at(name, i, *v);
        }
        self
    }

    pub fn u64(&mut self, name: &str, v: u64) -> &mut Self {
        let f = self.field(name);
        assert!(matches!(f.kind, U64), "{name}");
        self.bytes[f.offset..f.offset + 8].copy_from_slice(&v.to_le_bytes());
        self
    }

    pub fn text(&mut self, name: &str, s: &str) -> &mut Self {
        let f = self.field(name);
        let Text(n) = f.kind else {
            panic!("{name} is not text")
        };
        let b = s.as_bytes();
        let len = b.len().min(n - 1);
        self.bytes[f.offset..f.offset + n].fill(0);
        self.bytes[f.offset..f.offset + len].copy_from_slice(&b[..len]);
        self
    }

    /// Writes a nested struct into element `i` of `name`.
    pub fn sub(&mut self, name: &str, i: usize, w: &Writer) -> &mut Self {
        let f = self.field(name);
        let Struct(l) = f.kind else {
            panic!("{name} is not a struct")
        };
        assert!(i < f.count && w.bytes.len() == l.size, "{name}[{i}]");
        let at = f.offset + i * l.size;
        self.bytes[at..at + l.size].copy_from_slice(&w.bytes);
        self
    }

    pub fn raw(&mut self, name: &str, b: &[u8]) -> &mut Self {
        let f = self.field(name);
        self.bytes[f.offset..f.offset + b.len()].copy_from_slice(b);
        self
    }
}

/// A whole packet: the header, then `body`.
pub fn packet(
    packet_id: u8,
    session_uid: u64,
    session_time: f32,
    player: u8,
    body: &[u8],
) -> Vec<u8> {
    let mut h = Writer::new(&HEADER);
    h.set("packetFormat", f64::from(FORMAT))
        .set("gameYear", 25.0)
        .set("gameMajorVersion", 1.0)
        .set("packetVersion", 1.0)
        .set("packetId", f64::from(packet_id))
        .u64("sessionUID", session_uid)
        .set("sessionTime", f64::from(session_time))
        .set("playerCarIndex", f64::from(player))
        .set("secondaryPlayerCarIndex", 255.0);
    let mut b = h.bytes;
    b.extend_from_slice(body);
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sizes the specification gives for whole packets.
    #[test]
    fn sizes_match_the_specification() {
        assert_eq!(HEADER.size, 29);
        let whole = |l: &Layout| HEADER.size + l.size;
        assert_eq!(whole(&SESSION), 753);
        assert_eq!(LAP.size, 57);
        assert_eq!(whole(&LAP_DATA), 1285);
        assert_eq!(whole(&EVENT), 45);
        assert_eq!(PARTICIPANT.size, 57);
        assert_eq!(whole(&PARTICIPANTS), 1284);
        assert_eq!(SETUP.size, 50);
        assert_eq!(whole(&CAR_SETUPS), 1133);
        assert_eq!(TELEMETRY.size, 60);
        assert_eq!(whole(&CAR_TELEMETRY), 1352);
        assert_eq!(STATUS.size, 55);
        assert_eq!(whole(&CAR_STATUS), 1239);
        assert_eq!(DAMAGE.size, 46);
        assert_eq!(whole(&CAR_DAMAGE), 1041);
        assert_eq!(whole(&SESSION_HISTORY), 1460);
        assert_eq!(whole(&MOTION_EX), 273);
        for id in 0..=20 {
            let known = body(id).is_some();
            assert_eq!(
                known,
                [1, 2, 3, 4, 5, 6, 7, 10, 11, 13].contains(&id),
                "{id}"
            );
        }
    }

    #[test]
    fn offsets_follow_the_packed_struct() {
        let at = |l: &Layout, n: &str| l.field(n).unwrap().offset;
        assert_eq!(at(&HEADER, "packetId"), 6);
        assert_eq!(at(&HEADER, "sessionUID"), 7);
        assert_eq!(at(&HEADER, "playerCarIndex"), 27);
        assert_eq!(at(&SESSION, "marshalZones"), 19);
        assert_eq!(at(&SESSION, "safetyCarStatus"), 124);
        assert_eq!(at(&SESSION, "timeOfDay"), 667);
        assert_eq!(at(&SESSION, "sector3LapDistanceStart"), 720);
        assert_eq!(at(&LAP, "carPosition"), 32);
        assert_eq!(at(&LAP, "resultStatus"), 45);
        assert_eq!(at(&PARTICIPANT, "name"), 7);
        assert_eq!(at(&TELEMETRY, "tyresPressure"), 40);
        assert_eq!(at(&STATUS, "visualTyreCompound"), 26);
        assert_eq!(at(&STATUS, "ersStoreEnergy"), 37);
        assert_eq!(at(&DAMAGE, "frontLeftWingDamage"), 28);
    }

    #[test]
    fn reads_what_was_written() {
        let mut car = Writer::new(&TELEMETRY);
        car.set("speed", 300.0)
            .set("gear", -1.0)
            .set_all("tyresPressure", &[22.5, 22.5, 23.0, 23.25]);
        let mut w = Writer::new(&CAR_TELEMETRY);
        w.sub("carTelemetryData", 3, &car)
            .set("suggestedGear", -1.0);
        let v = View::new(&CAR_TELEMETRY, &w.bytes);
        let c = v.sub("carTelemetryData", 3).unwrap();
        assert_eq!(c.f64("speed"), Some(300.0));
        assert_eq!(c.f64("gear"), Some(-1.0));
        assert_eq!(c.at("tyresPressure", 3), Some(23.25));
        assert_eq!(c.at("tyresPressure", 4), None, "past the array");
        assert_eq!(v.i8("suggestedGear"), Some(-1));
        assert_eq!(v.u8("suggestedGear"), None, "not a u8");
        assert!(v.sub("carTelemetryData", CARS).is_none());
        assert!(v.sub("suggestedGear", 0).is_none());
        assert_eq!(v.f64("nope"), None);

        let mut p = Writer::new(&PARTICIPANT);
        p.text("name", "Ada Lovelace");
        let pv = View::new(&PARTICIPANT, &p.bytes);
        assert_eq!(pv.text("name").as_deref(), Some("Ada Lovelace"));
        assert_eq!(pv.text("raceNumber"), None);
        p.text("name", &"x".repeat(40));
        assert_eq!(
            View::new(&PARTICIPANT, &p.bytes)
                .text("name")
                .unwrap()
                .len(),
            31
        );
        p.text("name", "");
        assert_eq!(View::new(&PARTICIPANT, &p.bytes).text("name"), None);

        let b = packet(id::LAP_DATA, 7, 1.5, 4, &[1, 2]);
        let h = View::new(&HEADER, &b);
        assert_eq!(h.f64("packetFormat"), Some(2025.0));
        assert_eq!(h.u64("sessionUID"), Some(7));
        assert_eq!(h.u8("playerCarIndex"), Some(4));
        assert_eq!(h.f64("sessionTime"), Some(1.5));
        assert_eq!(&b[29..], &[1, 2]);
        // A short buffer reads as missing, not as garbage.
        assert_eq!(View::new(&HEADER, &b[..10]).u64("sessionUID"), None);
    }

    #[test]
    fn channels_name_every_field() {
        let mut w = Writer::new(&STATUS);
        w.set("fuelInTank", 0.3).set("vehicleFIAFlags", -1.0);
        let v = View::new(&STATUS, &w.bytes);
        let ch = v.channels("f1.status");
        assert_eq!(ch.len(), STATUS.fields.len());
        let get = |n: &str| ch.iter().find(|c| c.name == n).unwrap().value.clone();
        assert_eq!(get("f1.status.fuelInTank"), json!(0.3));
        assert_eq!(get("f1.status.vehicleFIAFlags"), json!(-1));
        let mut d = Writer::new(&DAMAGE);
        d.set_all("tyresWear", &[1.5, 2.0, 0.0, 0.0]);
        let o = View::new(&DAMAGE, &d.bytes).object();
        assert_eq!(o["tyresWear"], json!([1.5, 2.0, 0.0, 0.0]));
        let s = View::new(&PARTICIPANT, &Writer::new(&PARTICIPANT).bytes).object();
        assert!(s.get("name").is_none(), "empty text is left out");
        assert_eq!(
            s["liveryColours"][0],
            json!({"red": 0, "green": 0, "blue": 0})
        );
        assert_eq!(round_sig(0.0), 0.0);
        assert_eq!(round_sig(f64::from(0.3f32)), 0.3);
        assert_eq!(round_sig(f64::from(1234.5677f32)), 1234.568);
    }
}
