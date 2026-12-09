//! Le Mans Ultimate and rFactor 2 adapter.
//!
//! Both games give their plugins the same ISI structs (`InternalsPlugin.hpp`).
//! Le Mans Ultimate publishes them itself in one named mapping, `LMU_Data`;
//! rFactor 2 needs the rF2SharedMemoryMapPlugin, which writes one mapping
//! per buffer. What every field becomes is listed in `docs/data.md`.
//!
//! The parsing works on plain bytes so it is testable on any OS; the
//! mappings are opened through `vr_core::shm`.

pub mod convert;
pub mod layout;
#[cfg(test)]
mod race_tests;
pub mod rest;
pub mod snapshot;
mod source;
pub mod tracker;

use vr_core::SourceError;
use vr_core::shm::Mapped;

pub use source::{LmuSource, Rf2Buffers, Rf2Source};
pub use tracker::Tracker;

pub const GAME_LMU: &str = "lmu";
pub const GAME_RF2: &str = "rf2";

/// The mapping Le Mans Ultimate writes.
pub const LMU_MAP: &str = "LMU_Data";
/// The lock the game holds while it writes `LMU_Data`.
pub const LMU_LOCK_MAP: &str = "LMU_SharedMemoryLockData";
/// The rF2SharedMemoryMapPlugin's mappings.
pub const RF2_TELEMETRY_MAP: &str = "$rFactor2SMMP_Telemetry$";
pub const RF2_SCORING_MAP: &str = "$rFactor2SMMP_Scoring$";
pub const RF2_RULES_MAP: &str = "$rFactor2SMMP_Rules$";
pub const RF2_EXTENDED_MAP: &str = "$rFactor2SMMP_Extended$";
pub const RF2_PIT_INFO_MAP: &str = "$rFactor2SMMP_PitInfo$";
pub const RF2_WEATHER_MAP: &str = "$rFactor2SMMP_Weather$";

const RF2_MISSING: &str = "rFactor 2 telemetry not found (is the game running, with \
     rFactor2SharedMemoryMapPlugin64.dll in Bin64/Plugins and enabled in \
     UserData/player/CustomPluginVariables.JSON?)";

/// `game` instead of the mapping's name when shared memory cannot be had
/// on this OS.
fn windows_only(game: &str) -> impl Fn(SourceError) -> SourceError + '_ {
    move |e| match e {
        SourceError::Unsupported(_) => {
            SourceError::Unsupported(format!("{game} telemetry is only available on Windows"))
        }
        e => e,
    }
}

/// Open the live Le Mans Ultimate telemetry (Windows only), with the
/// game's REST API for the pit menu.
pub fn open_lmu() -> Result<LmuSource<Mapped>, SourceError> {
    let mem = Mapped::open(
        LMU_MAP,
        "Le Mans Ultimate telemetry not found (is the game running and on track?)",
    )
    .map_err(windows_only("Le Mans Ultimate"))?;
    let src = LmuSource::with_tracker(mem, source::shared_tracker())
        .with_rest(rest::Rest::new(Box::new(rest::Http::lmu())));
    // Older builds without the lock: two equal copies alone.
    Ok(match Mapped::open(LMU_LOCK_MAP, "no lock") {
        Ok(lock) => src.with_lock(lock),
        Err(_) => src,
    })
}

/// Open the live rFactor 2 telemetry through the plugin (Windows only).
pub fn open_rf2() -> Result<Rf2Source<Mapped>, SourceError> {
    let optional = |name: &str| Mapped::open(name, RF2_MISSING).ok();
    let bufs = Rf2Buffers {
        telemetry: Mapped::open(RF2_TELEMETRY_MAP, RF2_MISSING)
            .map_err(windows_only("rFactor 2"))?,
        scoring: Mapped::open(RF2_SCORING_MAP, RF2_MISSING)?,
        rules: optional(RF2_RULES_MAP),
        extended: optional(RF2_EXTENDED_MAP),
        pit_info: optional(RF2_PIT_INFO_MAP),
        weather: optional(RF2_WEATHER_MAP),
    };
    Ok(Rf2Source::with_tracker(bufs, source::shared_tracker()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_mappings() {
        assert!(std::sync::Arc::ptr_eq(
            &source::shared_tracker(),
            &source::shared_tracker()
        ));
        #[cfg(not(windows))]
        {
            assert!(
                matches!(open_lmu(), Err(SourceError::Unsupported(m)) if m == "Le Mans Ultimate telemetry is only available on Windows")
            );
            assert!(
                matches!(open_rf2(), Err(SourceError::Unsupported(m)) if m == "rFactor 2 telemetry is only available on Windows")
            );
        }
    }
}
