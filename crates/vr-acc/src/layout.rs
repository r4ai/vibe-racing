//! The three shared-memory pages of Assetto Corsa Competizione, field by
//! field in the order of the C structs of the official "ACC Shared Memory
//! Documentation" (1.8.12), under `#pragma pack(4)`, text in UTF-16.
//!
//! Assetto Corsa (the first) writes pages under the same names with other
//! layouts; [`is_acc`] tells them apart. Fields the game documents as "not
//! used in ACC" keep their place and are passed on like the others.

use std::sync::LazyLock;

use vr_core::layout::{Layout, Ty, View, def};

const NOT_SET: &str = "not set by ACC";

/// `SPageFilePhysics`: the player's car, every physics step.
pub static PHYSICS: LazyLock<Layout> = LazyLock::new(|| {
    use Ty::{F32, I32};
    Layout::new(
        "SPageFilePhysics",
        4,
        &[
            def("packetId", I32).desc("step counter"),
            def("gas", F32).unit("0..1"),
            def("brake", F32).unit("0..1"),
            def("fuel", F32).unit("L"),
            def("gear", I32).desc("0 reverse, 1 neutral, 2 first"),
            def("rpms", I32).unit("rpm"),
            def("steerAngle", F32).unit("-1..1").desc("steering input"),
            def("speedKmh", F32).unit("km/h"),
            def("velocity", F32).n(3).unit("m/s").desc("world x, y, z"),
            def("accG", F32).n(3).unit("G").desc("car x, y, z"),
            def("wheelSlip", F32).n(4).desc("FL, FR, RL, RR"),
            def("wheelLoad", F32).n(4).unit("N").desc(NOT_SET),
            def("wheelsPressure", F32).n(4).unit("psi"),
            def("wheelAngularSpeed", F32).n(4).unit("rad/s"),
            def("tyreWear", F32).n(4).desc(NOT_SET),
            def("tyreDirtyLevel", F32).n(4).desc(NOT_SET),
            def("tyreCoreTemperature", F32).n(4).unit("°C"),
            def("camberRAD", F32).n(4).unit("rad").desc(NOT_SET),
            def("suspensionTravel", F32).n(4).unit("m"),
            def("drs", F32).desc(NOT_SET),
            def("tc", F32).desc("traction control slip ratio limit"),
            def("heading", F32).unit("rad"),
            def("pitch", F32).unit("rad"),
            def("roll", F32).unit("rad"),
            def("cgHeight", F32).unit("m").desc(NOT_SET),
            def("carDamage", F32)
                .n(5)
                .desc("front, rear, left, right, centre"),
            def("numberOfTyresOut", I32).desc(NOT_SET),
            def("pitLimiterOn", I32),
            def("abs", F32).desc("ABS slip ratio limit"),
            def("kersCharge", F32).desc(NOT_SET),
            def("kersInput", F32).desc(NOT_SET),
            def("autoShifterOn", I32),
            def("rideHeight", F32).n(2).unit("m").desc(NOT_SET),
            def("turboBoost", F32),
            def("ballast", F32).unit("kg").desc(NOT_SET),
            def("airDensity", F32).desc(NOT_SET),
            def("airTemp", F32).unit("°C"),
            def("roadTemp", F32).unit("°C"),
            def("localAngularVel", F32).n(3).unit("rad/s"),
            def("finalFF", F32).desc("force feedback signal"),
            def("performanceMeter", F32).desc(NOT_SET),
            def("engineBrake", I32).desc(NOT_SET),
            def("ersRecoveryLevel", I32).desc(NOT_SET),
            def("ersPowerLevel", I32).desc(NOT_SET),
            def("ersHeatCharging", I32).desc(NOT_SET),
            def("ersIsCharging", I32).desc(NOT_SET),
            def("kersCurrentKJ", F32).desc(NOT_SET),
            def("drsAvailable", I32).desc(NOT_SET),
            def("drsEnabled", I32).desc(NOT_SET),
            def("brakeTemp", F32).n(4).unit("°C"),
            def("clutch", F32).unit("0..1"),
            def("tyreTempI", F32).n(4).unit("°C").desc(NOT_SET),
            def("tyreTempM", F32).n(4).unit("°C").desc(NOT_SET),
            def("tyreTempO", F32).n(4).unit("°C").desc(NOT_SET),
            def("isAIControlled", I32),
            def("tyreContactPoint", F32)
                .n(12)
                .unit("m")
                .desc("4 × x, y, z"),
            def("tyreContactNormal", F32).n(12).desc("4 × x, y, z"),
            def("tyreContactHeading", F32).n(12).desc("4 × x, y, z"),
            def("brakeBias", F32).unit("0..1").desc("front share"),
            def("localVelocity", F32)
                .n(3)
                .unit("m/s")
                .desc("car x, y, z"),
            def("P2PActivations", I32).desc(NOT_SET),
            def("P2PStatus", I32).desc(NOT_SET),
            def("currentMaxRpm", I32).unit("rpm").desc(NOT_SET),
            def("mz", F32).n(4).desc(NOT_SET),
            def("fx", F32).n(4).desc(NOT_SET),
            def("fy", F32).n(4).desc(NOT_SET),
            def("slipRatio", F32).n(4),
            def("slipAngle", F32).n(4).unit("rad"),
            def("tcinAction", I32),
            def("absInAction", I32),
            def("suspensionDamage", F32).n(4).unit("0..1"),
            def("tyreTemp", F32)
                .n(4)
                .unit("°C")
                .desc("core, as tyreCoreTemperature"),
            def("waterTemp", F32).unit("°C"),
            def("brakePressure", F32).n(4),
            def("frontBrakeCompound", I32).desc("pad compound, 0 = pad 1"),
            def("rearBrakeCompound", I32).desc("pad compound, 0 = pad 1"),
            def("padLife", F32).n(4).unit("mm"),
            def("discLife", F32).n(4).unit("mm"),
            def("ignitionOn", I32),
            def("starterEngineOn", I32),
            def("isEngineRunning", I32),
            def("kerbVibration", F32),
            def("slipVibrations", F32),
            def("gVibrations", F32),
            def("absVibrations", F32),
        ],
    )
});

/// `SPageFileGraphic`: laps, flags, the session and every car's place.
pub static GRAPHICS: LazyLock<Layout> = LazyLock::new(|| {
    use Ty::{F32, I32, Wide};
    Layout::new(
        "SPageFileGraphic",
        4,
        &[
            def("packetId", I32).desc("update counter"),
            def("status", I32).desc("0 off, 1 replay, 2 live, 3 pause"),
            def("session", I32).desc("-1 unknown, 0 practice, 1 qualify, 2 race, 3 hotlap, 4 time attack, 5 drift, 6 drag, 7 hotstint, 8 hotlap superpole"),
            def("currentTime", Wide(15)),
            def("lastTime", Wide(15)),
            def("bestTime", Wide(15)),
            def("split", Wide(15)),
            def("completedLaps", I32),
            def("position", I32),
            def("iCurrentTime", I32).unit("ms"),
            def("iLastTime", I32).unit("ms"),
            def("iBestTime", I32).unit("ms"),
            def("sessionTimeLeft", F32).unit("ms"),
            def("distanceTraveled", F32).unit("m"),
            def("isInPit", I32),
            def("currentSectorIndex", I32),
            def("lastSectorTime", I32).unit("ms"),
            def("numberOfLaps", I32),
            def("tyreCompound", Wide(33)),
            def("replayTimeMultiplier", F32).desc(NOT_SET),
            def("normalizedCarPosition", F32).unit("0..1"),
            def("activeCars", I32),
            def("carCoordinates", F32)
                .n(180)
                .unit("m")
                .desc("60 × world x, y, z"),
            def("carID", I32).n(60),
            def("playerCarID", I32),
            def("penaltyTime", F32).unit("s"),
            def("flag", I32).desc("0 none, 1 blue, 2 yellow, 3 black, 4 white, 5 chequered, 6 penalty, 7 green, 8 orange"),
            def("penalty", I32).desc("PenaltyShortcut"),
            def("idealLineOn", I32),
            def("isInPitLane", I32),
            def("surfaceGrip", F32).desc(NOT_SET),
            def("mandatoryPitDone", I32),
            def("windSpeed", F32).unit("m/s"),
            def("windDirection", F32).unit("rad"),
            def("isSetupMenuVisible", I32),
            def("mainDisplayIndex", I32),
            def("secondaryDisplayIndex", I32),
            def("TC", I32),
            def("TCCut", I32),
            def("EngineMap", I32).desc("0 = map 1"),
            def("ABS", I32),
            def("fuelXLap", F32).unit("L").desc("average per lap"),
            def("rainLights", I32),
            def("flashingLights", I32),
            def("lightsStage", I32),
            def("exhaustTemperature", F32).unit("°C"),
            def("wiperLV", I32),
            def("driverStintTotalTimeLeft", I32).unit("ms"),
            def("driverStintTimeLeft", I32).unit("ms"),
            def("rainTyres", I32),
            def("sessionIndex", I32).desc("session of the weekend, from 0"),
            def("usedFuel", F32).unit("L").desc("since the last refuelling"),
            def("deltaLapTime", Wide(15)),
            def("iDeltaLapTime", I32).unit("ms"),
            def("estimatedLapTime", Wide(15)),
            def("iEstimatedLapTime", I32).unit("ms"),
            def("isDeltaPositive", I32),
            def("iSplit", I32).unit("ms"),
            def("isValidLap", I32),
            def("fuelEstimatedLaps", F32).unit("laps"),
            def("trackStatus", Wide(33)),
            def("missingMandatoryPits", I32).desc("255: no mandatory stop"),
            def("Clock", F32).unit("s").desc("time of day"),
            def("directionLightsLeft", I32),
            def("directionLightsRight", I32),
            def("GlobalYellow", I32),
            def("GlobalYellow1", I32),
            def("GlobalYellow2", I32),
            def("GlobalYellow3", I32),
            def("GlobalWhite", I32),
            def("GlobalGreen", I32),
            def("GlobalChequered", I32),
            def("GlobalRed", I32),
            def("mfdTyreSet", I32).desc("0 = set 1"),
            def("mfdFuelToAdd", F32).unit("L"),
            def("mfdTyrePressureLF", F32).unit("psi"),
            def("mfdTyrePressureRF", F32).unit("psi"),
            def("mfdTyrePressureLR", F32).unit("psi"),
            def("mfdTyrePressureRR", F32).unit("psi"),
            def("trackGripStatus", I32).desc("0 green, 1 fast, 2 optimum, 3 greasy, 4 damp, 5 wet, 6 flooded"),
            def("rainIntensity", I32).desc("0 none, 1 drizzle, 2 light, 3 medium, 4 heavy, 5 thunderstorm"),
            def("rainIntensityIn10min", I32),
            def("rainIntensityIn30min", I32),
            def("currentTyreSet", I32),
            def("strategyTyreSet", I32),
            def("gapAhead", I32).unit("ms"),
            def("gapBehind", I32).unit("ms"),
        ],
    )
});

/// `SPageFileStatic`: the car, the track and the rules, set as the session
/// loads.
pub static STATIC: LazyLock<Layout> = LazyLock::new(|| {
    use Ty::{F32, I32, Wide};
    Layout::new(
        "SPageFileStatic",
        4,
        &[
            def("smVersion", Wide(15)),
            def("acVersion", Wide(15)),
            def("numberOfSessions", I32),
            def("numCars", I32),
            def("carModel", Wide(33)),
            def("track", Wide(33)),
            def("playerName", Wide(33)),
            def("playerSurname", Wide(33)),
            def("playerNick", Wide(33)),
            def("sectorCount", I32),
            def("maxTorque", F32).desc(NOT_SET),
            def("maxPower", F32).desc(NOT_SET),
            def("maxRpm", I32).unit("rpm"),
            def("maxFuel", F32).unit("L"),
            def("suspensionMaxTravel", F32).n(4).unit("m").desc(NOT_SET),
            def("tyreRadius", F32).n(4).unit("m").desc(NOT_SET),
            def("maxTurboBoost", F32).desc(NOT_SET),
            def("deprecated_1", F32),
            def("deprecated_2", F32),
            def("penaltiesEnabled", I32),
            def("aidFuelRate", F32),
            def("aidTireRate", F32),
            def("aidMechanicalDamage", F32),
            def("aidAllowTyreBlankets", I32),
            def("aidStability", F32),
            def("aidAutoClutch", I32),
            def("aidAutoBlip", I32),
            def("hasDRS", I32).desc(NOT_SET),
            def("hasERS", I32).desc(NOT_SET),
            def("hasKERS", I32).desc(NOT_SET),
            def("kersMaxJ", F32).desc(NOT_SET),
            def("engineBrakeSettingsCount", I32).desc(NOT_SET),
            def("ersPowerControllerCount", I32).desc(NOT_SET),
            def("trackSPlineLength", F32).unit("m").desc(NOT_SET),
            def("trackConfiguration", Wide(33)).desc(NOT_SET),
            def("ersMaxJ", F32).desc(NOT_SET),
            def("isTimedRace", I32).desc(NOT_SET),
            def("hasExtraLap", I32).desc(NOT_SET),
            def("carSkin", Wide(33)).desc(NOT_SET),
            def("reversedGridPositions", I32).desc(NOT_SET),
            def("PitWindowStart", I32).unit("ms"),
            def("PitWindowEnd", I32).unit("ms"),
            def("isOnline", I32),
            def("dryTyresName", Wide(33)),
            def("wetTyresName", Wide(33)),
        ],
    )
});

/// The newest shared memory version of the first Assetto Corsa; ACC writes
/// a later one.
const AC1_LAST_VERSION: (u32, u32) = (1, 7);

/// `"1.9"` → (1, 9).
fn version(s: &str) -> Option<(u32, u32)> {
    let mut parts = s.trim().split('.');
    let major = parts.next()?.trim().parse().ok()?;
    let minor = parts.next().map_or(Some(0), |m| m.trim().parse().ok())?;
    Some((major, minor))
}

/// Whether the static page is ACC's (`Some(true)`), the first Assetto
/// Corsa's (`Some(false)`), or not filled in yet (`None`). Both games use
/// the same mapping names: ACC writes a shared memory version after 1.7
/// and names its dry and wet tyres, which the first game has no room for.
pub fn is_acc(static_page: &[u8]) -> Option<bool> {
    let v = View::new(&STATIC, static_page);
    if let Some(sm) = v.text("smVersion").as_deref().and_then(version) {
        return Some(sm > AC1_LAST_VERSION);
    }
    (v.text("dryTyresName").is_some() || v.text("wetTyresName").is_some()).then_some(true)
}

#[cfg(test)]
mod tests {
    use vr_core::layout::Writer;

    use super::*;

    fn at(l: &Layout, name: &str) -> usize {
        l.field(name).unwrap().offset
    }

    #[test]
    fn physics_offsets_match_the_c_struct() {
        // Up to localVelocity as in the first game (580 bytes there).
        assert_eq!(at(&PHYSICS, "velocity"), 32);
        assert_eq!(at(&PHYSICS, "tyreCoreTemperature"), 152);
        assert_eq!(at(&PHYSICS, "carDamage"), 224);
        assert_eq!(at(&PHYSICS, "airTemp"), 288);
        assert_eq!(at(&PHYSICS, "brakeTemp"), 348);
        assert_eq!(at(&PHYSICS, "clutch"), 364);
        assert_eq!(at(&PHYSICS, "brakeBias"), 564);
        assert_eq!(at(&PHYSICS, "localVelocity"), 568);
        // ACC's own, after it.
        assert_eq!(at(&PHYSICS, "P2PActivations"), 580);
        assert_eq!(at(&PHYSICS, "slipRatio"), 640);
        assert_eq!(at(&PHYSICS, "tcinAction"), 672);
        assert_eq!(at(&PHYSICS, "suspensionDamage"), 680);
        assert_eq!(at(&PHYSICS, "waterTemp"), 712);
        assert_eq!(at(&PHYSICS, "padLife"), 740);
        assert_eq!(at(&PHYSICS, "discLife"), 756);
        assert_eq!(at(&PHYSICS, "absVibrations"), 796);
        assert_eq!(PHYSICS.size, 800);
    }

    #[test]
    fn graphics_offsets_match_the_c_struct() {
        // Text of 15 UTF-16 units leaves 2 bytes before the next number.
        assert_eq!(at(&GRAPHICS, "currentTime"), 12);
        assert_eq!(at(&GRAPHICS, "completedLaps"), 132);
        assert_eq!(at(&GRAPHICS, "sessionTimeLeft"), 152);
        assert_eq!(at(&GRAPHICS, "tyreCompound"), 176);
        assert_eq!(at(&GRAPHICS, "normalizedCarPosition"), 248);
        assert_eq!(at(&GRAPHICS, "activeCars"), 252);
        assert_eq!(at(&GRAPHICS, "carCoordinates"), 256);
        assert_eq!(at(&GRAPHICS, "carID"), 256 + 720);
        assert_eq!(at(&GRAPHICS, "playerCarID"), 1216);
        assert_eq!(at(&GRAPHICS, "flag"), 1224);
        assert_eq!(at(&GRAPHICS, "windSpeed"), 1248);
        assert_eq!(at(&GRAPHICS, "TC"), 1268);
        assert_eq!(at(&GRAPHICS, "sessionIndex"), 1320);
        assert_eq!(at(&GRAPHICS, "deltaLapTime"), 1328);
        assert_eq!(at(&GRAPHICS, "iDeltaLapTime"), 1360);
        assert_eq!(at(&GRAPHICS, "trackStatus"), 1416);
        assert_eq!(at(&GRAPHICS, "missingMandatoryPits"), 1484);
        assert_eq!(at(&GRAPHICS, "Clock"), 1488);
        assert_eq!(at(&GRAPHICS, "mfdTyreSet"), 1532);
        assert_eq!(at(&GRAPHICS, "trackGripStatus"), 1556);
        assert_eq!(at(&GRAPHICS, "strategyTyreSet"), 1576);
        assert_eq!(at(&GRAPHICS, "gapBehind"), 1584);
        assert_eq!(GRAPHICS.size, 1588);
    }

    #[test]
    fn static_offsets_match_the_c_struct() {
        assert_eq!(at(&STATIC, "numberOfSessions"), 60);
        assert_eq!(at(&STATIC, "carModel"), 68);
        assert_eq!(at(&STATIC, "sectorCount"), 400);
        assert_eq!(at(&STATIC, "maxFuel"), 416);
        assert_eq!(at(&STATIC, "penaltiesEnabled"), 464);
        assert_eq!(at(&STATIC, "trackConfiguration"), 524);
        assert_eq!(at(&STATIC, "PitWindowStart"), 676);
        assert_eq!(at(&STATIC, "isOnline"), 684);
        assert_eq!(at(&STATIC, "dryTyresName"), 688);
        assert_eq!(at(&STATIC, "wetTyresName"), 754);
        assert_eq!(STATIC.size, 820);
    }

    #[test]
    fn acc_is_told_from_the_first_game() {
        let page = |sm: &str, dry: &str| {
            let mut w = Writer::new(&STATIC);
            w.text("smVersion", sm).text("dryTyresName", dry);
            w.bytes
        };
        assert_eq!(is_acc(&page("1.9", "")), Some(true));
        assert_eq!(is_acc(&page("1.8", "")), Some(true));
        assert_eq!(is_acc(&page("1.7", "")), Some(false), "AC 1.14+");
        assert_eq!(is_acc(&page("1.5", "")), Some(false));
        assert_eq!(is_acc(&page("2", "")), Some(true));
        // Not written yet: the dry tyres still tell.
        assert_eq!(is_acc(&page("", "DHE2020")), Some(true));
        assert_eq!(is_acc(&page("", "")), None);
        assert_eq!(is_acc(&page("x.y", "")), None);
        // The first game's page is shorter: the tyre names lie beyond it.
        assert_eq!(is_acc(&page("1.7", "")[..688]), Some(false));
        assert_eq!(is_acc(&[]), None);
        assert_eq!(version(" 1.10 "), Some((1, 10)));
        assert_eq!(version("3"), Some((3, 0)));
    }
}
