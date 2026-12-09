//! The byte layouts of what Le Mans Ultimate and rFactor 2 share.
//!
//! Both games hand their plugins the same ISI structs (`InternalsPlugin.hpp`,
//! `#pragma pack(4)`): `TelemInfoV01` with four `TelemWheelV01`,
//! `ScoringInfoV01` and `VehicleScoringInfoV01`. They are declared once here.
//! LMU fills part of the bytes rFactor 2 keeps for future use with its own
//! values (TC, ABS, virtual energy...); in the rFactor 2 flavour those bytes
//! stay reserved, so they read as missing rather than as zeros.
//!
//! Around them:
//!
//! - LMU publishes one mapping, `LMU_Data` (`SharedMemoryInterface.hpp`,
//!   `SharedMemoryObjectOut`), declared after the ISI header restores the
//!   packing: its wrapper structs use the compiler's default (8 on x64).
//! - rFactor 2 publishes nothing itself; the rF2SharedMemoryMapPlugin writes
//!   one mapping per buffer (`$rFactor2SMMP_Telemetry$`...), each starting
//!   with a version block, all `#pragma pack(4)`.

use std::sync::LazyLock;

use vr_core::layout::{Def, Layout, Ty, def, pad};

/// Which game's reading of the shared structs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Flavor {
    Lmu,
    Rf2,
}

/// Cars in `LMU_Data`.
pub const LMU_MAX_VEHICLES: usize = 104;
/// Cars in the rF2 plugin's buffers.
pub const RF2_MAX_VEHICLES: usize = 128;
/// Slots of the rF2 plugin's damage tracking.
pub const RF2_MAX_MAPPED_IDS: usize = 512;

const PATH: usize = 260;
const SCORING_STREAM: usize = 65536;
const EVENTS: usize = 16;

pub static VEC3: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(
        "TelemVect3",
        4,
        &[def("x", Ty::F64), def("y", Ty::F64), def("z", Ty::F64)],
    )
});

fn vec3(name: &'static str, unit: &'static str, desc: &'static str) -> Def {
    def(name, Ty::Struct(&VEC3)).unit(unit).desc(desc)
}

fn f64_(name: &'static str, unit: &'static str) -> Def {
    def(name, Ty::F64).unit(unit)
}

fn wheel(flavor: Flavor) -> Layout {
    let mut d = vec![
        f64_("mSuspensionDeflection", "m"),
        f64_("mRideHeight", "m"),
        f64_("mSuspForce", "N").desc("pushrod load"),
        f64_("mBrakeTemp", "°C"),
        f64_("mBrakePressure", "").desc("0-1, driver input times brake balance"),
        f64_("mRotation", "rad/s"),
        f64_("mLateralPatchVel", "m/s"),
        f64_("mLongitudinalPatchVel", "m/s"),
        f64_("mLateralGroundVel", "m/s"),
        f64_("mLongitudinalGroundVel", "m/s"),
        f64_("mCamber", "rad").desc("positive is left for left wheels, right for right"),
        f64_("mLateralForce", "N"),
        f64_("mLongitudinalForce", "N"),
        f64_("mTireLoad", "N"),
        f64_("mGripFract", "").desc("fraction of the contact patch sliding"),
        f64_("mPressure", "kPa"),
        f64_("mTemperature", "K")
            .n(3)
            .desc("left, centre, right (not inside/outside)"),
        f64_("mWear", "").desc("0-1, fraction of maximum"),
        def("mTerrainName", Ty::Str(16)),
        def("mSurfaceType", Ty::U8)
            .desc("0 dry, 1 wet, 2 grass, 3 dirt, 4 gravel, 5 rumble strip, 6 special"),
        def("mFlat", Ty::Bool),
        def("mDetached", Ty::Bool),
        def("mStaticUndeflectedRadius", Ty::U8).unit("cm"),
        f64_("mVerticalTireDeflection", "m"),
        f64_("mWheelYLocation", "m"),
        f64_("mToe", "rad"),
        f64_("mTireCarcassTemperature", "K"),
        f64_("mTireInnerLayerTemperature", "K").n(3),
    ];
    match flavor {
        Flavor::Lmu => d.extend([
            def("mOptimalTemp", Ty::F32).unit("°C"),
            def("mCompoundIndex", Ty::U8),
            def("mCompoundType", Ty::U8).desc("0 soft, 1 medium, 2 hard, 3 wet"),
            pad("mExpansion", 18),
        ]),
        Flavor::Rf2 => d.push(pad("mExpansion", 24)),
    }
    Layout::new("TelemWheelV01", 4, &d)
}

pub static LMU_WHEEL: LazyLock<Layout> = LazyLock::new(|| wheel(Flavor::Lmu));
pub static RF2_WHEEL: LazyLock<Layout> = LazyLock::new(|| wheel(Flavor::Rf2));

/// The name of the wheel array: LMU's header says `mWheels`, rFactor 2's
/// `mWheel`.
pub fn wheels_field(flavor: Flavor) -> &'static str {
    match flavor {
        Flavor::Lmu => "mWheels",
        Flavor::Rf2 => "mWheel",
    }
}

fn telem(flavor: Flavor) -> Layout {
    let mut d = vec![
        def("mID", Ty::I32).desc("slot id"),
        f64_("mDeltaTime", "s"),
        f64_("mElapsedTime", "s").desc("session time"),
        def("mLapNumber", Ty::I32),
        f64_("mLapStartET", "s"),
        def("mVehicleName", Ty::Str(64)),
        def("mTrackName", Ty::Str(64)),
        vec3("mPos", "m", "world position"),
        vec3("mLocalVel", "m/s", "x left, y up, z back"),
        vec3("mLocalAccel", "m/s²", "x left, y up, z back"),
        def("mOri", Ty::Struct(&VEC3))
            .n(3)
            .desc("orientation matrix rows"),
        vec3(
            "mLocalRot",
            "rad/s",
            "+x pitches up, +y yaws right, +z rolls right",
        ),
        vec3("mLocalRotAccel", "rad/s²", ""),
        def("mGear", Ty::I32).desc("-1 reverse, 0 neutral"),
        f64_("mEngineRPM", "rpm"),
        f64_("mEngineWaterTemp", "°C"),
        f64_("mEngineOilTemp", "°C"),
        f64_("mClutchRPM", "rpm"),
        f64_("mUnfilteredThrottle", "").desc("0-1"),
        f64_("mUnfilteredBrake", "").desc("0-1"),
        f64_("mUnfilteredSteering", "").desc("-1 left .. 1 right"),
        f64_("mUnfilteredClutch", "").desc("0-1"),
        f64_("mFilteredThrottle", "").desc("0-1, after aids"),
        f64_("mFilteredBrake", "").desc("0-1, after aids"),
        f64_("mFilteredSteering", "").desc("-1 left .. 1 right, after aids"),
        f64_("mFilteredClutch", "").desc("0-1, after aids"),
        f64_("mSteeringShaftTorque", "N·m"),
        f64_("mFront3rdDeflection", "m"),
        f64_("mRear3rdDeflection", "m"),
        f64_("mFrontWingHeight", "m"),
        f64_("mFrontRideHeight", "m"),
        f64_("mRearRideHeight", "m"),
        f64_("mDrag", "N"),
        f64_("mFrontDownforce", "N"),
        f64_("mRearDownforce", "N"),
        f64_("mFuel", "L"),
        f64_("mEngineMaxRPM", "rpm"),
        def("mScheduledStops", Ty::U8),
        def("mOverheating", Ty::Bool),
        def("mDetached", Ty::Bool).desc("a part other than a wheel came off"),
        def("mHeadlights", Ty::Bool),
        def("mDentSeverity", Ty::U8)
            .n(8)
            .desc("8 places around the car: 0 none, 1 some, 2 more"),
        f64_("mLastImpactET", "s"),
        f64_("mLastImpactMagnitude", ""),
        vec3("mLastImpactPos", "m", ""),
        f64_("mEngineTorque", "N·m"),
        def("mCurrentSector", Ty::I32).desc("0-based; sign bit set in the pit lane"),
        def("mSpeedLimiter", Ty::U8),
        def("mMaxGears", Ty::U8),
        def("mFrontTireCompoundIndex", Ty::U8),
        def("mRearTireCompoundIndex", Ty::U8),
        f64_("mFuelCapacity", "L"),
        def("mFrontFlapActivated", Ty::U8),
        def("mRearFlapActivated", Ty::U8),
        def("mRearFlapLegalStatus", Ty::U8).desc("0 disallowed, 1 detected, 2 allowed"),
        def("mIgnitionStarter", Ty::U8).desc("0 off, 1 ignition, 2 starter"),
        def("mFrontTireCompoundName", Ty::Str(18)),
        def("mRearTireCompoundName", Ty::Str(18)),
        def("mSpeedLimiterAvailable", Ty::U8),
        def("mAntiStallActivated", Ty::U8),
        pad("mUnused", 2),
        def("mVisualSteeringWheelRange", Ty::F32).unit("deg"),
        f64_("mRearBrakeBias", "").desc("fraction of braking on the rear"),
        f64_("mTurboBoostPressure", ""),
        def("mPhysicsToGraphicsOffset", Ty::F32).n(3).unit("m"),
        def("mPhysicalSteeringWheelRange", Ty::F32).unit("deg"),
        f64_("mDeltaBest", "s"),
        f64_("mBatteryChargeFraction", "").desc("0-1"),
        f64_("mElectricBoostMotorTorque", "N·m"),
        f64_("mElectricBoostMotorRPM", "rpm"),
        f64_("mElectricBoostMotorTemperature", "°C"),
        f64_("mElectricBoostWaterTemperature", "°C"),
        def("mElectricBoostMotorState", Ty::U8)
            .desc("0 unavailable, 1 inactive, 2 propulsion, 3 regeneration"),
    ];
    match flavor {
        Flavor::Lmu => {
            d.extend([
                def("mLapInvalidated", Ty::Bool),
                def("mABSActive", Ty::Bool),
                def("mTCActive", Ty::Bool),
                def("mSpeedLimiterActive", Ty::Bool),
                def("mWiperState", Ty::U8).desc("0 off, 1 auto, 2 slow, 3 fast"),
            ]);
            for n in [
                "mTC",
                "mTCMax",
                "mTCSlip",
                "mTCSlipMax",
                "mTCCut",
                "mTCCutMax",
                "mABS",
                "mABSMax",
                "mMotorMap",
                "mMotorMapMax",
                "mMigration",
                "mMigrationMax",
                "mFrontAntiSway",
                "mFrontAntiSwayMax",
                "mRearAntiSway",
                "mRearAntiSwayMax",
            ] {
                d.push(def(n, Ty::U8));
            }
            d.extend([
                def("mLiftAndCoastProgress", Ty::U8).desc("0-255"),
                def("mTrackLimitsSteps", Ty::U8),
                def("mRegen", Ty::F32).unit("kW"),
                def("mStateOfCharge", Ty::F32).unit("%"),
                def("mVirtualEnergy", Ty::F32).desc("0-1"),
                def("mTimeGapCarAhead", Ty::F32).unit("s"),
                def("mTimeGapCarBehind", Ty::F32).unit("s"),
                def("mTimeGapPlaceAhead", Ty::F32).unit("s"),
                def("mTimeGapPlaceBehind", Ty::F32).unit("s"),
                def("mVehicleModel", Ty::Str(30)),
                def("mVehicleClass", Ty::U8)
                    .desc("0 Hypercar, 2 LMP2 ELMS, 3 LMP2, 4 LMP3, 5 GTE, 6 GT3, 8 pace car"),
                def("mVehicleChampionship", Ty::U8),
                pad("mExpansion", 20),
            ]);
        }
        Flavor::Rf2 => d.push(pad("mExpansion", 103)),
    }
    let wheel: &'static Layout = match flavor {
        Flavor::Lmu => &LMU_WHEEL,
        Flavor::Rf2 => &RF2_WHEEL,
    };
    d.push(
        def(wheels_field(flavor), Ty::Struct(wheel))
            .n(4)
            .desc("LF, RF, LR, RR"),
    );
    Layout::new("TelemInfoV01", 4, &d)
}

pub static LMU_TELEM: LazyLock<Layout> = LazyLock::new(|| telem(Flavor::Lmu));
pub static RF2_TELEM: LazyLock<Layout> = LazyLock::new(|| telem(Flavor::Rf2));

fn scoring_info(flavor: Flavor) -> Layout {
    let mut d = vec![
        def("mTrackName", Ty::Str(64)),
        def("mSession", Ty::I32)
            .desc("0 test day, 1-4 practice, 5-8 qualifying, 9 warmup, 10-13 race"),
        f64_("mCurrentET", "s"),
        f64_("mEndET", "s"),
        def("mMaxLaps", Ty::I32),
        f64_("mLapDist", "m").desc("track length"),
        pad("mResultsStream", 8),
        def("mNumVehicles", Ty::I32),
        def("mGamePhase", Ty::U8).desc(
            "0 before, 1 recon laps, 2 grid walk, 3 formation, 4 countdown, 5 green, \
             6 full course yellow, 7 stopped, 8 over, 9 paused",
        ),
        def("mYellowFlagState", Ty::I8).desc(
            "-1 invalid, 0 none, 1 pending, 2 pits closed, 3 pit lead lap, 4 pits open, \
             5 last lap, 6 resume, 7 race halt",
        ),
        def("mSectorFlag", Ty::I8)
            .n(3)
            .desc("local yellow per sector"),
        def("mStartLight", Ty::U8),
        def("mNumRedLights", Ty::U8),
        def("mInRealtime", Ty::Bool).desc("driving, not at the monitor"),
        def("mPlayerName", Ty::Str(32)),
        def("mPlrFileName", Ty::Str(64)),
        f64_("mDarkCloud", "").desc("0-1"),
        f64_("mRaining", "").desc("0-1"),
        f64_("mAmbientTemp", "°C"),
        f64_("mTrackTemp", "°C"),
        vec3("mWind", "m/s", ""),
        f64_("mMinPathWetness", "").desc("0-1"),
        f64_("mMaxPathWetness", "").desc("0-1"),
        def("mGameMode", Ty::U8).desc("1 server, 2 client, 3 both"),
        def("mIsPasswordProtected", Ty::Bool),
        def("mServerPort", Ty::U16),
        def("mServerPublicIP", Ty::U32),
        def("mMaxPlayers", Ty::I32),
        def("mServerName", Ty::Str(32)),
        def("mStartET", Ty::F32)
            .unit("s")
            .desc("start time of the event, after midnight"),
        f64_("mAvgPathWetness", "").desc("0-1"),
    ];
    match flavor {
        Flavor::Lmu => d.extend([
            def("mSessionTimeRemaining", Ty::F32).unit("s"),
            def("mTimeOfDay", Ty::F32).unit("s").desc("0-86400"),
            def("mIsFixedSetup", Ty::Bool),
            def("mTrackGripLevel", Ty::U8).desc("0 green, 1 low, 2 medium, 3 high, 4 saturated"),
            def("mCloudCoverage", Ty::U8).desc(
                "0 clear, 1 light clouds, 2 partially cloudy, 3 mostly cloudy, 4 overcast, \
                 5 cloudy & drizzle, 6 cloudy & light rain, 7 overcast & light rain, \
                 8 overcast & rain, 9 overcast & heavy rain, 10 overcast & storm",
            ),
            def("mTrackLimitsStepsPerPenalty", Ty::U8),
            def("mTrackLimitsStepsPerPoint", Ty::U8),
            pad("mExpansion", 187),
        ]),
        Flavor::Rf2 => d.push(pad("mExpansion", 200)),
    }
    d.push(pad("mVehicle", 8));
    Layout::new("ScoringInfoV01", 4, &d)
}

pub static LMU_SCORING_INFO: LazyLock<Layout> = LazyLock::new(|| scoring_info(Flavor::Lmu));
pub static RF2_SCORING_INFO: LazyLock<Layout> = LazyLock::new(|| scoring_info(Flavor::Rf2));

fn vehicle(flavor: Flavor) -> Layout {
    let mut d = vec![
        def("mID", Ty::I32).desc("slot id"),
        def("mDriverName", Ty::Str(32)),
        def("mVehicleName", Ty::Str(64)),
        def("mTotalLaps", Ty::I16).desc("laps completed"),
        def("mSector", Ty::I8).desc("0 sector 3, 1 sector 1, 2 sector 2"),
        def("mFinishStatus", Ty::I8).desc("0 none, 1 finished, 2 DNF, 3 DQ"),
        f64_("mLapDist", "m"),
        f64_("mPathLateral", "m"),
        f64_("mTrackEdge", "m"),
        f64_("mBestSector1", "s"),
        f64_("mBestSector2", "s").desc("best sector 2 plus sector 1"),
        f64_("mBestLapTime", "s"),
        f64_("mLastSector1", "s"),
        f64_("mLastSector2", "s").desc("last sector 2 plus sector 1"),
        f64_("mLastLapTime", "s"),
        f64_("mCurSector1", "s"),
        f64_("mCurSector2", "s").desc("current sector 2 plus sector 1"),
        def("mNumPitstops", Ty::I16),
        def("mNumPenalties", Ty::I16).desc("outstanding"),
        def("mIsPlayer", Ty::Bool),
        def("mControl", Ty::I8).desc("-1 nobody, 0 local player, 1 local AI, 2 remote, 3 replay"),
        def("mInPits", Ty::Bool).desc("between pit entrance and exit"),
        def("mPlace", Ty::U8).desc("1-based"),
        def("mVehicleClass", Ty::Str(32)),
        f64_("mTimeBehindNext", "s"),
        def("mLapsBehindNext", Ty::I32),
        f64_("mTimeBehindLeader", "s"),
        def("mLapsBehindLeader", Ty::I32),
        f64_("mLapStartET", "s"),
        vec3("mPos", "m", "world position"),
        vec3("mLocalVel", "m/s", "x left, y up, z back"),
        vec3("mLocalAccel", "m/s²", "x left, y up, z back"),
        def("mOri", Ty::Struct(&VEC3))
            .n(3)
            .desc("orientation matrix rows"),
        vec3("mLocalRot", "rad/s", ""),
        vec3("mLocalRotAccel", "rad/s²", ""),
        def("mHeadlights", Ty::U8),
        def("mPitState", Ty::U8).desc("0 none, 1 request, 2 entering, 3 stopped, 4 exiting"),
        def("mServerScored", Ty::U8),
        def("mIndividualPhase", Ty::U8),
        def("mQualification", Ty::I32).desc("1-based, -1 invalid"),
        f64_("mTimeIntoLap", "s"),
        f64_("mEstimatedLapTime", "s"),
        def("mPitGroup", Ty::Str(24)),
        def("mFlag", Ty::U8).desc("0 green, 6 blue"),
        def("mUnderYellow", Ty::Bool),
        def("mCountLapFlag", Ty::U8).desc("0 lap and time not counted, 1 lap only, 2 both"),
        def("mInGarageStall", Ty::Bool),
        def("mUpgradePack", Ty::U8).n(16),
        def("mPitLapDist", Ty::F32).unit("m"),
        def("mBestLapSector1", Ty::F32).unit("s"),
        def("mBestLapSector2", Ty::F32).unit("s"),
    ];
    match flavor {
        Flavor::Lmu => d.extend([
            def("mSteamID", Ty::U64),
            def("mVehFilename", Ty::Str(32)),
            def("mAttackMode", Ty::I16),
            def("mFuelFraction", Ty::U8).desc("fuel or battery left, 0-255"),
            def("mDRSState", Ty::Bool),
            pad("mExpansion", 4),
        ]),
        Flavor::Rf2 => d.push(pad("mExpansion", 48)),
    }
    Layout::new("VehicleScoringInfoV01", 4, &d)
}

pub static LMU_VEHICLE: LazyLock<Layout> = LazyLock::new(|| vehicle(Flavor::Lmu));
pub static RF2_VEHICLE: LazyLock<Layout> = LazyLock::new(|| vehicle(Flavor::Rf2));

// ----- LMU_Data (SharedMemoryInterface.hpp) -----

/// `ApplicationStateV01`, inside the ISI header: pack 4.
pub static LMU_APP_STATE: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(
        "ApplicationStateV01",
        4,
        &[
            def("mAppWindow", Ty::U64).hidden(),
            def("mWidth", Ty::U32).unit("px"),
            def("mHeight", Ty::U32).unit("px"),
            def("mRefreshRate", Ty::U32).unit("Hz"),
            def("mWindowed", Ty::U32),
            def("mOptionsLocation", Ty::U8)
                .desc("0 main UI, 1 track loading, 2 monitor, 3 on track"),
            def("mOptionsPage", Ty::Str(31)),
            pad("mExpansion", 204),
        ],
    )
});

pub static LMU_GENERIC: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(
        "SharedMemoryGeneric",
        8,
        &[
            def("events", Ty::U32)
                .n(EVENTS)
                .desc("per SharedMemoryEvent: enter, exit, startup, shutdown, load, unload, start/end session, enter/exit realtime, scoring, telemetry, init/uninit application, set environment, FFB"),
            def("gameVersion", Ty::I32),
            def("FFBTorque", Ty::F32),
            def("appInfo", Ty::Struct(&LMU_APP_STATE)),
        ],
    )
});

pub static LMU_PATHS: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(
        "SharedMemoryPathData",
        8,
        &[
            def("userData", Ty::Str(PATH)),
            def("customVariables", Ty::Str(PATH)),
            def("stewardResults", Ty::Str(PATH)),
            def("playerProfile", Ty::Str(PATH)),
            def("pluginsFolder", Ty::Str(PATH)),
        ],
    )
});

pub static LMU_SCORING: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(
        "SharedMemoryScoringData",
        8,
        &[
            def("scoringInfo", Ty::Struct(&LMU_SCORING_INFO)),
            def("scoringStreamSize", Ty::U64).unit("bytes"),
            def("vehScoringInfo", Ty::Struct(&LMU_VEHICLE)).n(LMU_MAX_VEHICLES),
            // Text, passed on in the session info rather than every second.
            def("scoringStream", Ty::Str(SCORING_STREAM)).hidden(),
        ],
    )
});

pub static LMU_TELEMETRY: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(
        "SharedMemoryTelemetryData",
        8,
        &[
            def("activeVehicles", Ty::U8),
            def("playerVehicleIdx", Ty::U8),
            def("playerHasVehicle", Ty::Bool),
            def("telemInfo", Ty::Struct(&LMU_TELEM)).n(LMU_MAX_VEHICLES),
        ],
    )
});

/// The whole `LMU_Data` mapping.
pub static LMU_OBJECT: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(
        "SharedMemoryObjectOut",
        8,
        &[
            def("generic", Ty::Struct(&LMU_GENERIC)),
            def("paths", Ty::Struct(&LMU_PATHS)),
            def("scoring", Ty::Struct(&LMU_SCORING)),
            def("telemetry", Ty::Struct(&LMU_TELEMETRY)),
        ],
    )
});

// ----- rF2SharedMemoryMapPlugin (rF2State.h) -----

fn version_block() -> [Def; 2] {
    [
        def("mVersionUpdateBegin", Ty::U32).hidden(),
        def("mVersionUpdateEnd", Ty::U32).hidden(),
    ]
}

fn buffer(name: &'static str, with_size: bool, body: &[Def]) -> Layout {
    let mut d = version_block().to_vec();
    if with_size {
        d.push(def("mBytesUpdatedHint", Ty::I32).hidden());
    }
    d.extend_from_slice(body);
    Layout::new(name, 4, &d)
}

pub static RF2_TELEMETRY: LazyLock<Layout> = LazyLock::new(|| {
    buffer(
        "rF2Telemetry",
        true,
        &[
            def("mNumVehicles", Ty::I32),
            def("mVehicles", Ty::Struct(&RF2_TELEM)).n(RF2_MAX_VEHICLES),
        ],
    )
});

pub static RF2_SCORING: LazyLock<Layout> = LazyLock::new(|| {
    buffer(
        "rF2Scoring",
        true,
        &[
            def("mScoringInfo", Ty::Struct(&RF2_SCORING_INFO)),
            def("mVehicles", Ty::Struct(&RF2_VEHICLE)).n(RF2_MAX_VEHICLES),
        ],
    )
});

pub static RF2_RULES_ACTION: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(
        "TrackRulesActionV01",
        4,
        &[
            def("mCommand", Ty::I32),
            def("mID", Ty::I32),
            f64_("mET", "s"),
        ],
    )
});

pub static RF2_RULES_PARTICIPANT: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(
        "TrackRulesParticipantV01",
        4,
        &[
            def("mID", Ty::I32),
            def("mFrozenOrder", Ty::I16),
            def("mPlace", Ty::I16),
            def("mYellowSeverity", Ty::F32),
            f64_("mCurrentRelativeDistance", "m"),
            def("mRelativeLaps", Ty::I32),
            def("mColumnAssignment", Ty::I32)
                .desc("0 left .. 4 right, 5 invalid, 6 free choice, 7 pending"),
            def("mPositionAssignment", Ty::I32).desc("0-based within the column, -1 invalid"),
            def("mPitsOpen", Ty::U8),
            def("mUpToSpeed", Ty::Bool),
            pad("mUnused", 2),
            f64_("mGoalRelativeDistance", "m"),
            def("mMessage", Ty::Str(96)),
            pad("mExpansion", 192),
        ],
    )
});

pub static RF2_TRACK_RULES: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(
        "TrackRulesV01",
        4,
        &[
            f64_("mCurrentET", "s"),
            def("mStage", Ty::I32)
                .desc("0 formation init, 1 formation, 2 normal, 3 caution init, 4 caution"),
            def("mPoleColumn", Ty::I32),
            def("mNumActions", Ty::I32),
            pad("mAction", 8),
            def("mNumParticipants", Ty::I32),
            def("mYellowFlagDetected", Ty::Bool),
            def("mYellowFlagLapsWasOverridden", Ty::U8),
            def("mSafetyCarExists", Ty::Bool),
            def("mSafetyCarActive", Ty::Bool),
            def("mSafetyCarLaps", Ty::I32),
            def("mSafetyCarThreshold", Ty::F32),
            f64_("mSafetyCarLapDist", "m"),
            def("mSafetyCarLapDistAtStart", Ty::F32).unit("m"),
            def("mPitLaneStartDist", Ty::F32).unit("m"),
            def("mTeleportLapDist", Ty::F32).unit("m"),
            pad("mInputExpansion", 256),
            def("mYellowFlagState", Ty::I8),
            def("mYellowFlagLaps", Ty::I16),
            def("mSafetyCarInstruction", Ty::I32).desc("0 no change, 1 go active, 2 head for pits"),
            def("mSafetyCarSpeed", Ty::F32).unit("m/s"),
            def("mSafetyCarMinimumSpacing", Ty::F32).unit("m"),
            def("mSafetyCarMaximumSpacing", Ty::F32).unit("m"),
            def("mMinimumColumnSpacing", Ty::F32).unit("m"),
            def("mMaximumColumnSpacing", Ty::F32).unit("m"),
            def("mMinimumSpeed", Ty::F32).unit("m/s"),
            def("mMaximumSpeed", Ty::F32).unit("m/s"),
            def("mMessage", Ty::Str(96)),
            pad("mParticipant", 8),
            pad("mInputOutputExpansion", 256),
        ],
    )
});

pub static RF2_RULES: LazyLock<Layout> = LazyLock::new(|| {
    buffer(
        "rF2Rules",
        true,
        &[
            def("mTrackRules", Ty::Struct(&RF2_TRACK_RULES)),
            def("mActions", Ty::Struct(&RF2_RULES_ACTION)).n(RF2_MAX_VEHICLES),
            def("mParticipants", Ty::Struct(&RF2_RULES_PARTICIPANT)).n(RF2_MAX_VEHICLES),
        ],
    )
});

pub static RF2_PHYSICS_OPTIONS: LazyLock<Layout> = LazyLock::new(|| {
    let mut d: Vec<Def> = [
        ("mTractionControl", "0 off - 3 high"),
        ("mAntiLockBrakes", "0 off - 2 high"),
        ("mStabilityControl", "0 off - 2 high"),
        ("mAutoShift", "0 off, 1 up, 2 down, 3 all"),
        ("mAutoClutch", ""),
        ("mInvulnerable", ""),
        ("mOppositeLock", ""),
        ("mSteeringHelp", "0 off - 3 high"),
        ("mBrakingHelp", "0 off - 2 high"),
        ("mSpinRecovery", ""),
        ("mAutoPit", ""),
        ("mAutoLift", ""),
        ("mAutoBlip", ""),
        ("mFuelMult", "0x-7x"),
        ("mTireMult", "0x-7x"),
        ("mMechFail", "0 off, 1 normal, 2 time scaled"),
        ("mAllowPitcrewPush", ""),
        ("mRepeatShifts", ""),
        ("mHoldClutch", ""),
        ("mAutoReverse", ""),
        ("mAlternateNeutral", ""),
        ("mAIControl", ""),
    ]
    .into_iter()
    .map(|(n, desc)| def(n, Ty::U8).desc(desc))
    .collect();
    d.extend([
        pad("mUnused1", 1),
        pad("mUnused2", 1),
        def("mManualShiftOverrideTime", Ty::F32).unit("s"),
        def("mAutoShiftOverrideTime", Ty::F32).unit("s"),
        def("mSpeedSensitiveSteering", Ty::F32),
        def("mSteerRatioSpeed", Ty::F32).unit("m/s"),
    ]);
    Layout::new("PhysicsOptionsV01", 4, &d)
});

pub static RF2_TRACKED_DAMAGE: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(
        "rF2TrackedDamage",
        4,
        &[
            f64_("mMaxImpactMagnitude", ""),
            f64_("mAccumulatedImpactMagnitude", ""),
        ],
    )
});

pub static RF2_VEH_SCORING_CAPTURE: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(
        "rF2VehScoringCapture",
        4,
        &[
            def("mID", Ty::I32),
            def("mPlace", Ty::U8),
            def("mIsPlayer", Ty::Bool),
            def("mFinishStatus", Ty::I8),
        ],
    )
});

pub static RF2_SESSION_TRANSITION: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(
        "rF2SessionTransitionCapture",
        4,
        &[
            def("mGamePhase", Ty::U8),
            def("mSession", Ty::I32),
            def("mNumScoringVehicles", Ty::I32),
            def("mScoringVehicles", Ty::Struct(&RF2_VEH_SCORING_CAPTURE)).n(RF2_MAX_VEHICLES),
        ],
    )
});

pub static RF2_EXTENDED: LazyLock<Layout> = LazyLock::new(|| {
    let mut d = version_block().to_vec();
    d.extend([
        def("mVersion", Ty::Str(12)),
        def("is64bit", Ty::Bool),
        def("mPhysics", Ty::Struct(&RF2_PHYSICS_OPTIONS)),
        // 512 slots of two numbers: too many to pass on every second.
        def("mTrackedDamages", Ty::Struct(&RF2_TRACKED_DAMAGE))
            .n(RF2_MAX_MAPPED_IDS)
            .hidden(),
        def("mInRealtimeFC", Ty::Bool),
        def("mMultimediaThreadStarted", Ty::Bool),
        def("mSimulationThreadStarted", Ty::Bool),
        def("mSessionStarted", Ty::Bool),
        def("mTicksSessionStarted", Ty::U64),
        def("mTicksSessionEnded", Ty::U64),
        def(
            "mSessionTransitionCapture",
            Ty::Struct(&RF2_SESSION_TRANSITION),
        )
        .hidden(),
        def("mDisplayedMessageUpdateCapture", Ty::Str(128)),
        def("mDirectMemoryAccessEnabled", Ty::Bool),
        def("mTicksStatusMessageUpdated", Ty::U64),
        def("mStatusMessage", Ty::Str(128)),
        def("mTicksLastHistoryMessageUpdated", Ty::U64),
        def("mLastHistoryMessage", Ty::Str(128)),
        def("mCurrentPitSpeedLimit", Ty::F32).unit("m/s"),
        def("mSCRPluginEnabled", Ty::Bool),
        def("mSCRPluginDoubleFileType", Ty::I32),
        def("mTicksLSIPhaseMessageUpdated", Ty::U64),
        def("mLSIPhaseMessage", Ty::Str(96)),
        def("mTicksLSIPitStateMessageUpdated", Ty::U64),
        def("mLSIPitStateMessage", Ty::Str(96)),
        def("mTicksLSIOrderInstructionMessageUpdated", Ty::U64),
        def("mLSIOrderInstructionMessage", Ty::Str(96)),
        def("mTicksLSIRulesInstructionMessageUpdated", Ty::U64),
        def("mLSIRulesInstructionMessage", Ty::Str(96)),
        def("mUnsubscribedBuffersMask", Ty::I32),
        def("mHWControlInputEnabled", Ty::Bool),
        def("mWeatherControlInputEnabled", Ty::Bool),
        def("mRulesControlInputEnabled", Ty::Bool),
        def("mPluginControlInputEnabled", Ty::Bool),
    ]);
    Layout::new("rF2Extended", 4, &d)
});

pub static RF2_PIT_MENU: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(
        "PitMenuV01",
        4,
        &[
            def("mCategoryIndex", Ty::I32),
            def("mCategoryName", Ty::Str(32)),
            def("mChoiceIndex", Ty::I32),
            def("mChoiceString", Ty::Str(32)),
            def("mNumChoices", Ty::I32),
            pad("mExpansion", 256),
        ],
    )
});

pub static RF2_PIT_INFO: LazyLock<Layout> = LazyLock::new(|| {
    buffer(
        "rF2PitInfo",
        false,
        &[def("mPitMenu", Ty::Struct(&RF2_PIT_MENU))],
    )
});

pub static RF2_WEATHER_CONTROL: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(
        "WeatherControlInfoV01",
        4,
        &[
            f64_("mET", "s"),
            f64_("mRaining", "")
                .n(9)
                .desc("0-1 at nodes; [4] is the origin"),
            f64_("mCloudiness", "").desc("0 clear - 1 dark"),
            f64_("mAmbientTempK", "K"),
            f64_("mWindMaxSpeed", "m/s"),
            def("mApplyCloudinessInstantly", Ty::Bool),
            pad("mUnused", 3),
            pad("mExpansion", 508),
        ],
    )
});

pub static RF2_WEATHER: LazyLock<Layout> = LazyLock::new(|| {
    buffer(
        "rF2Weather",
        false,
        &[
            f64_("mTrackNodeSize", "m"),
            def("mWeatherInfo", Ty::Struct(&RF2_WEATHER_CONTROL)),
        ],
    )
});

/// The shared structs of one game.
#[derive(Debug, Clone, Copy)]
pub struct Isi {
    pub flavor: Flavor,
    pub telem: &'static Layout,
    pub info: &'static Layout,
    pub vehicle: &'static Layout,
}

impl Isi {
    pub fn of(flavor: Flavor) -> Self {
        match flavor {
            Flavor::Lmu => Self {
                flavor,
                telem: &LMU_TELEM,
                info: &LMU_SCORING_INFO,
                vehicle: &LMU_VEHICLE,
            },
            Flavor::Rf2 => Self {
                flavor,
                telem: &RF2_TELEM,
                info: &RF2_SCORING_INFO,
                vehicle: &RF2_VEHICLE,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(l: &Layout, name: &str) -> usize {
        l.field(name).unwrap().offset
    }

    #[test]
    fn isi_structs_have_the_header_sizes() {
        for f in [Flavor::Lmu, Flavor::Rf2] {
            let isi = Isi::of(f);
            assert_eq!(isi.telem.size, 1888, "{f:?} telemetry");
            assert_eq!(isi.info.size, 548, "{f:?} scoring info");
            assert_eq!(isi.vehicle.size, 584, "{f:?} vehicle scoring");
        }
        assert_eq!((LMU_WHEEL.size, RF2_WHEEL.size), (260, 260));
        assert_eq!(VEC3.size, 24);
    }

    #[test]
    fn isi_fields_sit_where_the_header_puts_them() {
        let t = &*RF2_TELEM;
        assert_eq!(at(t, "mDeltaTime"), 4, "doubles on 4 under pack(4)");
        assert_eq!(at(t, "mPos"), 160);
        assert_eq!(at(t, "mGear"), 352);
        assert_eq!(at(t, "mFuel"), 524);
        assert_eq!(at(t, "mElectricBoostMotorState"), 744);
        assert_eq!(at(t, "mWheel"), 1888 - 4 * 260);
        let l = &*LMU_TELEM;
        assert_eq!(at(l, "mLapInvalidated"), 745);
        assert_eq!(at(l, "mRegen"), 768);
        assert_eq!(at(l, "mVirtualEnergy"), 776);
        assert_eq!(at(l, "mVehicleModel"), 796);
        assert_eq!(at(l, "mWheels"), at(t, "mWheel"));
        assert_eq!(at(&RF2_WHEEL, "mPressure"), 120);
        assert_eq!(at(&RF2_WHEEL, "mSurfaceType"), 176);
        assert_eq!(at(&LMU_WHEEL, "mOptimalTemp"), 236);
        let v = &*LMU_VEHICLE;
        assert_eq!(at(v, "mLapDist"), 104);
        assert_eq!(at(v, "mPlace"), 199);
        assert_eq!(at(v, "mTimeBehindNext"), 232);
        assert_eq!(at(v, "mSteamID"), 536, "an i64 on 4 under pack(4)");
        let s = &*LMU_SCORING_INFO;
        assert_eq!(at(s, "mCurrentET"), 68);
        assert_eq!(at(s, "mNumVehicles"), 104);
        assert_eq!(at(s, "mGamePhase"), 108);
        assert_eq!(at(s, "mAvgPathWetness"), 332);
        assert_eq!(at(s, "mTimeOfDay"), 344);
    }

    #[test]
    fn lmu_data_has_the_documented_sizes() {
        assert_eq!(LMU_APP_STATE.size, 260);
        assert_eq!(LMU_GENERIC.size, 332);
        assert_eq!(LMU_PATHS.size, 1300);
        assert_eq!(LMU_SCORING.size, 126_832);
        assert_eq!(LMU_TELEMETRY.size, 196_356);
        assert_eq!(LMU_OBJECT.size, 324_824);
        let o = &*LMU_OBJECT;
        assert_eq!(at(o, "paths"), 332);
        assert_eq!(at(o, "scoring"), 1632);
        assert_eq!(at(o, "telemetry"), 1632 + 126_832);
        assert_eq!(at(&LMU_SCORING, "scoringStreamSize"), 552, "size_t on 8");
        assert_eq!(at(&LMU_SCORING, "vehScoringInfo"), 560);
        assert_eq!(at(&LMU_TELEMETRY, "telemInfo"), 4);
    }

    #[test]
    fn rf2_plugin_buffers_have_the_documented_sizes() {
        assert_eq!(RF2_TELEMETRY.size, 241_680);
        assert_eq!(RF2_SCORING.size, 75_312);
        assert_eq!(RF2_RULES.size, 45_272);
        assert_eq!(RF2_EXTENDED.size, 10_152);
        assert_eq!(RF2_PIT_INFO.size, 340);
        assert_eq!(RF2_WEATHER.size, 632);
        assert_eq!(RF2_PHYSICS_OPTIONS.size, 40);
        assert_eq!(at(&RF2_TELEMETRY, "mVehicles"), 16);
        assert_eq!(at(&RF2_SCORING, "mScoringInfo"), 12);
        assert_eq!(at(&RF2_SCORING, "mVehicles"), 560);
        assert_eq!(at(&RF2_EXTENDED, "mCurrentPitSpeedLimit"), 9716);
    }
}
