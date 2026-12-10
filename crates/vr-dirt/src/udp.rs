//! Listening for the game. DiRT sends its packets to the address and port
//! set in `hardware_settings_config.xml`; nothing is sent back.

use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use vr_core::{Capabilities, Extras, Poll, SourceError, TelemetrySource};

use crate::convert::{CAPABILITIES, GAME, State};

/// The games' default port (F1's too: run one at a time, or move one).
pub const PORT: u16 = 20777;
/// Read at most this many packets in one go, so a flood cannot hold the
/// collector.
const MAX_PACKETS: usize = 512;
/// Without a packet for this long, the game has stopped sending: DiRT sends
/// only while driving.
const SILENT: Duration = Duration::from_secs(5);
const BUF: usize = 2048;

/// `127.0.0.1`, `0.0.0.0:20778`...; the port defaults to [`PORT`].
pub fn resolve(addr: &str) -> Result<SocketAddr, SourceError> {
    let with_port = if addr.contains(':') {
        addr.to_string()
    } else {
        format!("{addr}:{PORT}")
    };
    with_port
        .to_socket_addrs()
        .map_err(|e| SourceError::NotRunning(format!("DiRT: {addr}: {e}")))?
        .next()
        .ok_or_else(|| SourceError::NotRunning(format!("DiRT: {addr}: no address")))
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// DiRT over UDP.
pub struct UdpSource {
    sock: UdpSocket,
    state: State,
    heard: Option<Instant>,
}

impl UdpSource {
    /// Listens on `addr`. Fails when another program has the port.
    pub fn bind(addr: SocketAddr) -> Result<Self, SourceError> {
        let sock = UdpSocket::bind(addr).map_err(|e| {
            SourceError::NotRunning(format!("DiRT: cannot listen on UDP {addr}: {e}"))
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
                if let Some(f) = self.state.ingest(&buf[..n], now_ms()) {
                    self.heard = Some(Instant::now());
                    return Ok(Poll::Frame(Box::new(f)));
                }
            }
            if Instant::now() >= deadline {
                return Ok(if self.heard.is_none_or(|t| t.elapsed() > SILENT) {
                    Poll::Disconnected
                } else {
                    Poll::Idle
                });
            }
            let left = deadline.saturating_duration_since(Instant::now());
            std::thread::sleep(Duration::from_millis(2).min(left));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake;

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
        assert_eq!((src.game(), src.capabilities()), ("dirt", CAPABILITIES));
        assert!(src.reconnectable());
        assert!(src.extras().is_none());
        let t0 = Instant::now();
        assert!(matches!(
            src.poll(Duration::from_millis(30)).unwrap(),
            Poll::Disconnected
        ));
        assert!(t0.elapsed() >= Duration::from_millis(30), "waits it out");

        let game = UdpSocket::bind("127.0.0.1:0").unwrap();
        // Not a DiRT packet (F1's, say): ignored, not heard.
        game.send_to(&[1u8; 100], addr).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        assert!(matches!(
            src.poll(Duration::from_millis(20)).unwrap(),
            Poll::Disconnected
        ));
        game.send_to(&fake::packet(&[]), addr).unwrap();
        let f = frame(&mut src).expect("a frame");
        assert_eq!(f.game, "dirt");
        let wall = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        assert!((wall - f.timestamp_ms).abs() < 60_000, "{}", f.timestamp_ms);
        assert!(src.extras().is_some());

        src.heard = Some(Instant::now() - SILENT - Duration::from_millis(1));
        assert!(matches!(
            src.poll(Duration::ZERO).unwrap(),
            Poll::Disconnected
        ));
        src.heard = Some(Instant::now() - SILENT + Duration::from_millis(500));
        assert!(matches!(src.poll(Duration::ZERO).unwrap(), Poll::Idle));
    }

    #[test]
    fn addresses() {
        assert_eq!(PORT, 20777);
        assert_eq!(
            resolve("127.0.0.1").unwrap(),
            "127.0.0.1:20777".parse().unwrap()
        );
        assert_eq!(resolve("0.0.0.0:20778").unwrap().port(), 20778);
        let e = resolve("no such host.invalid").unwrap_err().to_string();
        assert!(e.contains("DiRT"), "{e}");
        let taken = UdpSocket::bind("127.0.0.1:0").unwrap();
        let e = UdpSource::bind(taken.local_addr().unwrap())
            .err()
            .unwrap()
            .to_string();
        assert!(e.contains("DiRT: cannot listen"), "{e}");
    }
}
