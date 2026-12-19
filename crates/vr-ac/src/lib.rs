//! Assetto Corsa adapter.
//!
//! The game writes three shared-memory pages (`Local\acpmf_physics`,
//! `Local\acpmf_graphics`, `Local\acpmf_static`) about the player's car and
//! answers UDP clients on port 9996. CrewChief's in-game app adds a fourth
//! page, `Local\acpmf_crewchief`, with every car on track. After a session the
//! game leaves its results in `Documents\Assetto Corsa\out\race_out.json`.
//!
//! See `docs/data.md` for every value and where it goes. The parsing works on
//! plain byte slices so it is testable on any OS; only [`pages`] touches the
//! Win32 API.

pub mod bindings;
mod convert;
pub mod layout;
pub mod pages;
mod session;
mod source;
pub mod udp;

use std::path::Path;

pub use convert::{GAME, Snapshot, build_frame};
pub use pages::{Mapped, MemoryPages, Page, Pages};
pub use session::Tracker;
pub use source::{AcSource, results_path};
pub use udp::UdpSource;

/// Open the live game (Windows only). With the user's documents folder, the
/// results the game writes after each session come along.
pub fn open_live(documents: Option<&Path>) -> Result<AcSource<Mapped>, vr_core::SourceError> {
    let src = AcSource::new(not_competizione(Mapped::open()?)?);
    Ok(match documents {
        Some(d) => src.with_results(results_path(d)),
        None => src,
    })
}

/// Assetto Corsa Competizione writes pages of the same names: tell them
/// apart by the shared memory version, which the first game left at 1.7.
fn not_competizione<P: Pages>(mut pages: P) -> Result<P, vr_core::SourceError> {
    let statics = pages.read(Page::Static, 0, Page::Static.size());
    let version = statics
        .as_deref()
        .and_then(|s| layout::View::new(&layout::STATIC, s).text("smVersion"));
    let newer = version.as_deref().is_some_and(|v| {
        let mut parts = v.trim().split('.').map(|p| p.trim().parse::<u32>().ok());
        let major = parts.next().flatten();
        let minor = parts.next().flatten().unwrap_or(0);
        major.is_some_and(|m| (m, minor) > (1, 7))
    });
    if newer {
        return Err(vr_core::SourceError::NotRunning(
            "this shared memory is Assetto Corsa Competizione's: use --game acc".into(),
        ));
    }
    Ok(pages)
}

/// Assetto Corsa's UDP telemetry from the game's PC, e.g. `127.0.0.1` or
/// `gamepc:9996`.
pub fn open_udp(host: &str) -> Result<UdpSource, vr_core::SourceError> {
    UdpSource::open(udp::resolve(host)?)
}

#[cfg(test)]
mod tests {
    use vr_core::SourceError;

    use super::*;

    fn with_version(v: Option<&str>) -> Result<MemoryPages, SourceError> {
        let m = MemoryPages::default();
        if let Some(v) = v {
            let mut w = layout::Writer::new(&layout::STATIC);
            w.text("smVersion", v);
            m.set(Page::Static, w.bytes.clone());
        }
        not_competizione(m)
    }

    #[test]
    fn competizione_pages_are_refused() {
        for v in ["1.8", "1.9", "2", " 1.10 "] {
            assert!(
                matches!(with_version(Some(v)), Err(SourceError::NotRunning(m)) if m == "this shared memory is Assetto Corsa Competizione's: use --game acc"),
                "{v}"
            );
        }
        for v in [
            Some("1.7"),
            Some("1.5"),
            Some("1"),
            Some(""),
            Some("x"),
            None,
        ] {
            assert!(with_version(v).is_ok(), "{v:?}");
        }
    }
}
