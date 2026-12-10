//! Live for Speed adapter.
//!
//! LFS shares its telemetry in three documented ways (`doc/InSim.txt` of the
//! game, <https://www.lfs.net/programmer/insim>), each optional:
//!
//! - OutGauge (UDP, `cfg.txt`): the player's dashboard. Enough on its own.
//! - OutSim (UDP, `cfg.txt`): the car's motion, and with `OutSim Opts 1ff`
//!   its inputs and wheels.
//! - InSim (TCP, `/insim 29999`): every car, laps, splits, pit stops,
//!   penalties, flags, the track and the session.
//!
//! BeamNG.drive sends the same OutGauge and OutSim packets; [`open_beamng`]
//! reads them as game `beamng`.
//!
//! See `docs/data.md` for every value and where it goes. The parsing works
//! on byte slices, so it runs and is tested on any OS.

mod convert;
#[doc(hidden)]
pub mod fake;
pub mod layout;
pub mod race;
pub mod source;
mod text;

pub use convert::{GAME, GAME_BEAMNG, OG_QUIET_MS, STALE_MS, State, Udp, classify};
pub use source::{Addrs, BEAMNG_PORT, INSIM_PORT, LfsSource, OUTGAUGE_PORT, OUTSIM_PORT};

/// Listen for and connect to Live for Speed running on `host`
/// (`127.0.0.1` for this computer): OutGauge on UDP 30000, OutSim on UDP
/// 30001, InSim on TCP 29999 (`host:port` for another InSim port).
pub fn open(host: &str) -> Result<LfsSource, vr_core::SourceError> {
    LfsSource::bind(Addrs::for_host(host)?)
}

/// Listen for BeamNG.drive's OutGauge (and OutSim, on the same port) on
/// `addr` (`127.0.0.1`, or `0.0.0.0` for another PC; port 4444 unless
/// given). BeamNG has no InSim: the player's car only.
pub fn open_beamng(addr: &str) -> Result<LfsSource, vr_core::SourceError> {
    LfsSource::beamng(source::udp_addr(addr, BEAMNG_PORT)?)
}
