//! Assetto Corsa Competizione adapter.
//!
//! The game writes three shared-memory pages (`Local\acpmf_physics`,
//! `Local\acpmf_graphics`, `Local\acpmf_static`) about the player's car,
//! with the place of every car on track, and answers the broadcasting
//! protocol on UDP (`127.0.0.1:9000` by default, configured in
//! `Documents\Assetto Corsa Competizione\Config\broadcasting.json`) with the
//! entry list, the standings, the laps and the sectors of every car.
//!
//! See `docs/data.md` for every value and where it goes. The parsing works on
//! plain byte slices and a loopback socket, so it is testable on any OS; only
//! [`vr_core::shm::Mapped`] touches the Win32 API.

pub mod bindings;
pub mod broadcast;
mod convert;
pub mod layout;
#[cfg(test)]
mod race_tests;
mod source;
mod tracker;

use std::path::Path;

use vr_core::SourceError;
use vr_core::shm::Mapped;

pub use convert::{GAME, Snapshot, build_frame};
pub use layout::is_acc;
pub use source::AccSource;
pub use tracker::Tracker;

const PHYSICS_PAGE: &str = r"Local\acpmf_physics";
const GRAPHICS_PAGE: &str = r"Local\acpmf_graphics";
const STATIC_PAGE: &str = r"Local\acpmf_static";
const MISSING: &str = "start Assetto Corsa Competizione and drive out of the pits";

/// Open the live game (Windows only), with the broadcast as
/// `broadcasting.json` in the user's documents folder says.
pub fn open_live() -> Result<AccSource<Mapped>, SourceError> {
    open_live_in(dirs::document_dir().as_deref())
}

/// [`open_live`] with the documents folder given.
pub fn open_live_in(documents: Option<&Path>) -> Result<AccSource<Mapped>, SourceError> {
    let statics = Mapped::open(STATIC_PAGE, MISSING).map_err(|e| match e {
        SourceError::Unsupported(_) => SourceError::Unsupported(
            "Assetto Corsa Competizione telemetry is only available on Windows".into(),
        ),
        e => e,
    })?;
    // Assetto Corsa writes pages of the same names.
    let page = vr_core::shm::SharedMemory::read_upto(&statics, 0, layout::STATIC.size);
    if page.as_deref().and_then(is_acc) == Some(false) {
        return Err(SourceError::NotRunning(source::AC1.into()));
    }
    let src = AccSource::with_tracker(
        Mapped::open(PHYSICS_PAGE, MISSING)?,
        Mapped::open(GRAPHICS_PAGE, MISSING)?,
        statics,
        source::shared_tracker(),
    );
    // The broadcast is a bonus: without it, the pages alone.
    Ok(
        match broadcast::Config::load(documents).map(broadcast::Client::open) {
            Some(Ok(client)) => src.with_broadcast(client),
            _ => src,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_needs_windows() {
        #[cfg(not(windows))]
        assert!(matches!(
            open_live(),
            Err(SourceError::Unsupported(m))
                if m == "Assetto Corsa Competizione telemetry is only available on Windows"
        ));
        assert_eq!(GAME, "acc");
    }
}
