//! DiRT adapter: DiRT Rally 2.0, DiRT Rally and DiRT 4.
//!
//! The games send Codemasters' "extradata 3" packet over UDP, set up in
//! `hardware_settings_config.xml` (`<udp enabled="true" extradata="3" …>`):
//! 66 little-endian floats, 264 bytes, the player's car only. The adapter
//! listens and builds a frame from every packet.
//!
//! See `docs/data.md` for every value and where it goes. The parsing works
//! on byte slices, so it runs and is tested on any OS.

mod convert;
#[doc(hidden)]
pub mod fake;
pub mod layout;
pub mod udp;

pub use convert::{CAPABILITIES, GAME, State};
pub use udp::{PORT, UdpSource};

/// Listen for the game on `addr`, e.g. `127.0.0.1` (this PC) or `0.0.0.0`
/// (another PC); the port defaults to 20777.
pub fn open_udp(addr: &str) -> Result<UdpSource, vr_core::SourceError> {
    UdpSource::bind(udp::resolve(addr)?)
}

#[cfg(test)]
mod tests {
    use vr_core::TelemetrySource;

    #[test]
    fn opens_on_an_address() {
        let src = super::open_udp("127.0.0.1:0").unwrap();
        assert_eq!(src.game(), "dirt");
        assert!(src.local_addr().unwrap().ip().is_loopback());
        assert!(super::open_udp("no such host.invalid").is_err());
    }
}
