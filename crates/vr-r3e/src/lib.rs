//! RaceRoom Racing Experience adapter.
//!
//! The game always publishes its telemetry in the named shared memory
//! `$R3E`: one C struct (`r3e.h`, major version 3, `#pragma pack(1)`) with
//! the player's car in detail and every car in `DriverData[128]`, rewritten
//! every frame. There is no sequence number; the physics tick counter tells
//! complete copies from torn ones. What every field becomes is listed in
//! `docs/data.md`.
//!
//! The parsing works on plain bytes, so it is testable on any OS; the live
//! mapping is [`vr_core::shm::Mapped`].

mod convert;
pub mod layout;
#[cfg(test)]
mod race_tests;
mod source;
mod tracker;

use std::sync::{Arc, Mutex, OnceLock};

pub use source::R3eSource;
pub use tracker::Tracker;
pub use vr_core::shm::{Mapped, MemoryImage, SharedMemory};

/// Stable adapter id.
pub const GAME: &str = "r3e";
/// The name of the mapping.
pub const MEM_MAP_NAME: &str = "$R3E";

const MISSING: &str = "RaceRoom telemetry not found (is RaceRoom Racing Experience running?)";

/// What one process has learnt about the session, kept when the live
/// source is opened again.
fn shared_tracker() -> Arc<Mutex<Tracker>> {
    static T: OnceLock<Arc<Mutex<Tracker>>> = OnceLock::new();
    T.get_or_init(Arc::default).clone()
}

/// Open the live RaceRoom telemetry (Windows only).
pub fn open_live() -> Result<R3eSource<Mapped>, vr_core::SourceError> {
    let mem = Mapped::open(MEM_MAP_NAME, MISSING).map_err(|e| match e {
        vr_core::SourceError::Unsupported(_) => vr_core::SourceError::Unsupported(
            "RaceRoom telemetry is only available on Windows".into(),
        ),
        e => e,
    })?;
    Ok(R3eSource::with_tracker(mem, shared_tracker()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_tracker_per_process() {
        assert!(Arc::ptr_eq(&shared_tracker(), &shared_tracker()));
        #[cfg(not(windows))]
        assert!(
            matches!(open_live(), Err(vr_core::SourceError::Unsupported(m)) if m == "RaceRoom telemetry is only available on Windows")
        );
    }
}
