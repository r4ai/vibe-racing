//! Forza adapter: Forza Motorsport (2023), Forza Motorsport 7 and
//! Forza Horizon 4 / 5 / 6.
//!
//! The games send their "Data Out" telemetry as UDP packets to an address and
//! port set in their settings. Only the player's car is in them. The adapter
//! listens, tells the format by the packet's length and builds a frame from
//! every packet sent while the race is on.
//!
//! See `docs/data.md` for every value and where it goes. The parsing works
//! on byte slices, so it runs and is tested on any OS.

mod convert;
#[doc(hidden)]
pub mod fake;
pub mod layout;
pub mod udp;

pub use convert::{CAPABILITIES, GAME, State, celsius};
pub use layout::Format;
pub use udp::{PORT, UdpSource};

/// Listen for the game on `addr`, e.g. `127.0.0.1` (this PC) or
/// `0.0.0.0` (a console or another PC); the port defaults to 5300.
pub fn open_udp(addr: &str) -> Result<UdpSource, vr_core::SourceError> {
    UdpSource::bind(udp::resolve(addr)?)
}

#[cfg(test)]
mod tests {
    use vr_core::TelemetrySource;

    #[test]
    fn opens_on_an_address() {
        let src = super::open_udp("127.0.0.1:0").unwrap();
        assert_eq!(src.game(), "forza");
        assert!(src.local_addr().unwrap().ip().is_loopback());
        assert!(super::open_udp("no such host.invalid").is_err());
    }
}
