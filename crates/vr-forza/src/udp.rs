//! Listening for the game. Forza sends its packets to the address and port
//! set in its "Data Out" settings; nothing is sent back.

use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use vr_core::{Capabilities, Extras, Poll, SourceError, TelemetrySource};

use crate::convert::{CAPABILITIES, GAME, State};

/// The game has no default port; 5300 is the one companion apps and guides
/// conventionally use.
pub const PORT: u16 = 5300;
/// Read at most this many packets in one go, so a flood cannot hold the
/// collector.
const MAX_PACKETS: usize = 512;
/// Without a packet for this long, the game has stopped sending.
const SILENT: Duration = Duration::from_secs(5);
/// The largest packet is 331 bytes; longer datagrams are not Forza's.
const BUF: usize = 2048;

/// `127.0.0.1`, `0.0.0.0:5301`...; the port defaults to [`PORT`].
pub fn resolve(addr: &str) -> Result<SocketAddr, SourceError> {
    let with_port = if addr.contains(':') {
        addr.to_string()
    } else {
        format!("{addr}:{PORT}")
    };
    with_port
        .to_socket_addrs()
        .map_err(|e| SourceError::NotRunning(format!("Forza: {addr}: {e}")))?
        .next()
        .ok_or_else(|| SourceError::NotRunning(format!("Forza: {addr}: no address")))
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Forza over UDP.
pub struct UdpSource {
    sock: UdpSocket,
    state: State,
    heard: Option<Instant>,
}

impl UdpSource {
    /// Listens on `addr`. Fails when another program has the port.
    pub fn bind(addr: SocketAddr) -> Result<Self, SourceError> {
        let sock = UdpSocket::bind(addr).map_err(|e| {
            SourceError::NotRunning(format!("Forza: cannot listen on UDP {addr}: {e}"))
        })?;
        sock.set_nonblocking(true)?;
        Ok(Self {
            sock,
            state: State::default(),
            heard: None,
        })
    }

    pub fn local_addr(&self) -> Option<SocketAddr> {
        self.sock.local_addr().ok()
    }
}

impl TelemetrySource for UdpSource {
    fn game(&self) -> &str {
        GAME
    }

    fn capabilities(&self) -> Capabilities {
        CAPABILITIES
    }

    fn extras(&mut self) -> Option<Extras> {
        self.state.extras()
    }

    fn poll(&mut self, timeout: Duration) -> Result<Poll, SourceError> {
        let deadline = Instant::now() + timeout;
        let mut buf = [0u8; BUF];
        loop {
            for _ in 0..MAX_PACKETS {
                let n = match self.sock.recv(&mut buf) {
                    Ok(n) => n,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    // Windows reports an earlier send's ICMP error here; not ours.
                    Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => continue,
                    Err(e) => return Err(e.into()),
                };
                self.heard = Some(Instant::now());
                // In menus or paused: heard, but no frame.
                if let Some(f) = self.state.ingest(&buf[..n], now_ms()) {
                    return Ok(Poll::Frame(Box::new(f)));
                }
            }
            if self.heard.is_none_or(|t| t.elapsed() > SILENT) {
                // Not sending (yet, or any more).
                if Instant::now() >= deadline {
                    return Ok(Poll::Disconnected);
                }
            } else if Instant::now() >= deadline {
                return Ok(Poll::Idle);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            std::thread::sleep(Duration::from_millis(2).min(left));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::Drive;
    use crate::layout::Format;

    fn frame(src: &mut UdpSource) -> Option<Box<vr_core::Frame>> {
        (0..50).find_map(|_| match src.poll(Duration::from_millis(100)).unwrap() {
            Poll::Frame(f) => Some(f),
            _ => None,
        })
    }

    #[test]
    fn listens_on_loopback() {
        let mut src = UdpSource::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let addr = src.local_addr().unwrap();
        assert_eq!((src.game(), src.capabilities()), ("forza", CAPABILITIES));
        assert!(src.reconnectable());
        assert!(src.extras().is_none());
        // Nothing heard: not sending.
        let t0 = Instant::now();
        assert!(matches!(
            src.poll(Duration::from_millis(30)).unwrap(),
            Poll::Disconnected
        ));
        assert!(t0.elapsed() >= Duration::from_millis(30), "waits it out");

        let game = UdpSocket::bind("127.0.0.1:0").unwrap();
        // In the menus: heard, no frame.
        let mut d = Drive::new(Format::Motorsport);
        d.race_on = false;
        game.send_to(&d.packet(), addr).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        assert!(matches!(
            src.poll(Duration::from_millis(20)).unwrap(),
            Poll::Idle
        ));
        assert!(src.extras().is_none());
        // Not a Forza packet: ignored.
        game.send_to(&[1u8; 100], addr).unwrap();
        // On track.
        d.race_on = true;
        d.lap_number = 2;
        game.send_to(&d.packet(), addr).unwrap();
        let f = frame(&mut src).expect("a frame");
        assert_eq!(f.game, "forza");
        assert_eq!(f.player_car().unwrap().laps_completed, Some(2));
        let wall = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        assert!((wall - f.timestamp_ms).abs() < 60_000, "{}", f.timestamp_ms);
        assert!(src.extras().is_some());

        // Long silent: the game has gone.
        src.heard = Some(Instant::now() - SILENT - Duration::from_millis(1));
        assert!(matches!(
            src.poll(Duration::ZERO).unwrap(),
            Poll::Disconnected
        ));
        // Heard just now: idle, not gone.
        src.heard = Some(Instant::now());
        assert!(matches!(src.poll(Duration::ZERO).unwrap(), Poll::Idle));
    }

    #[test]
    fn addresses() {
        assert_eq!(PORT, 5300);
        assert_eq!(
            resolve("127.0.0.1").unwrap(),
            "127.0.0.1:5300".parse().unwrap()
        );
        assert_eq!(resolve("0.0.0.0:5301").unwrap().port(), 5301);
        let e = resolve("no such host.invalid").unwrap_err().to_string();
        assert!(e.contains("Forza"), "{e}");
        // The port is taken: say so.
        let taken = UdpSocket::bind("127.0.0.1:0").unwrap();
        let e = UdpSource::bind(taken.local_addr().unwrap())
            .err()
            .unwrap()
            .to_string();
        assert!(e.contains("Forza: cannot listen"), "{e}");
    }
}
