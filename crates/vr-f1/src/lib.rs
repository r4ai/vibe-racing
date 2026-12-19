//! F1 25 adapter.
//!
//! The game sends its telemetry as UDP packets (format 2025) to an address
//! set in Settings → Telemetry Settings: UDP 20777 on the same PC by
//! default. Every car is in them: positions, laps, gaps, tyres, damage. The
//! adapter listens, keeps the latest of each packet and builds a frame
//! whenever lap data arrives.
//!
//! See `docs/data.md` for every value and where it goes. The parsing works
//! on byte slices, so it runs and is tested on any OS.

pub mod bindings;
mod convert;
#[doc(hidden)]
pub mod fake;
pub mod layout;
mod tables;
pub mod udp;

pub use convert::{ERS_STORE_J, FUEL_KG_PER_L, GAME, State};
pub use udp::{PORT, UdpSource};

/// Listen for the game on `addr`, e.g. `127.0.0.1` (this PC) or
/// `0.0.0.0` (a console or another PC); the port defaults to 20777.
pub fn open_udp(addr: &str) -> Result<UdpSource, vr_core::SourceError> {
    UdpSource::bind(udp::resolve(addr)?)
}
