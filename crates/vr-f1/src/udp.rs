//! Listening for the game. F1 25 sends its packets to an address set in its
//! telemetry settings (UDP 20777 on the same PC by default); nothing is sent
//! back.

use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use vr_core::{Capabilities, Extras, Poll, SourceError, TelemetrySource};

use crate::convert::{GAME, State};

pub const PORT: u16 = 20777;
/// Read at most this many packets in one go, so a flood cannot hold the
/// collector.
const MAX_PACKETS: usize = 512;
/// Without a packet for this long, the game has left the session.
const SILENT: Duration = Duration::from_secs(5);
/// The largest packet is 1460 bytes.
const BUF: usize = 2048;
/// Frames wait this long after the first packet for the session packet
/// (twice a second), so that even the first tells the track and the kind.
const SETTLE: Duration = Duration::from_secs(1);

/// `127.0.0.1`, `0.0.0.0:20778`...; the port defaults to the game's.
pub fn resolve(addr: &str) -> Result<SocketAddr, SourceError> {
    let with_port = if addr.contains(':') {
        addr.to_string()
    } else {
        format!("{addr}:{PORT}")
    };
    with_port
        .to_socket_addrs()
        .map_err(|e| SourceError::NotRunning(format!("F1 25: {addr}: {e}")))?
        .next()
        .ok_or_else(|| SourceError::NotRunning(format!("F1 25: {addr}: no address")))
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// F1 25 over UDP.
pub struct UdpSource {
    sock: UdpSocket,
    state: State,
    heard: Option<Instant>,
    first: Option<Instant>,
}

impl UdpSource {
    /// Listens on `addr`. Fails when another program has the port.
    pub fn bind(addr: SocketAddr) -> Result<Self, SourceError> {
        let sock = UdpSocket::bind(addr).map_err(|e| {
            SourceError::NotRunning(format!("F1 25: cannot listen on UDP {addr}: {e}"))
        })?;
        sock.set_nonblocking(true)?;
        Ok(Self {
            sock,
            state: State::default(),
            heard: None,
            first: None,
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
        Capabilities::ALL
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
                let now = Instant::now();
                self.heard = Some(now);
                let first = *self.first.get_or_insert(now);
                if let Some(f) = self.state.ingest(&buf[..n], now_ms())
                    && (self.state.has_session() || first.elapsed() >= SETTLE)
                {
                    return Ok(Poll::Frame(Box::new(f)));
                }
            }
            if self.heard.is_none_or(|t| t.elapsed() > SILENT) {
                // Not in a session (yet, or any more).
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
    use crate::fake::{Car, Session};

    #[test]
    fn listens_and_waits_for_the_session() {
        let mut src = UdpSource::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let addr = src.local_addr().unwrap();
        assert_eq!(
            (src.game(), src.capabilities()),
            ("f1-25", Capabilities::ALL)
        );
        assert!(src.reconnectable());
        assert!(src.extras().is_none());
        // Nothing heard: not in a session.
        let t0 = Instant::now();
        assert!(matches!(
            src.poll(Duration::from_millis(30)).unwrap(),
            Poll::Disconnected
        ));
        assert!(t0.elapsed() >= Duration::from_millis(30), "waits it out");

        let game = UdpSocket::bind("127.0.0.1:0").unwrap();
        let s = Session::race(vec![Car::new("Ada", 4, 1), Car::new("Grace", 81, 2)]);
        // Lap data before the session packet waits for it...
        game.send_to(&s.lap_data(), addr).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        assert!(matches!(
            src.poll(Duration::from_millis(20)).unwrap(),
            Poll::Idle
        ));
        // ...which then comes along.
        for p in s.packets() {
            game.send_to(&p, addr).unwrap();
        }
        let f = (0..50)
            .find_map(|_| match src.poll(Duration::from_millis(100)).unwrap() {
                Poll::Frame(f) => Some(f),
                _ => None,
            })
            .expect("a frame");
        assert_eq!(f.session.track.as_ref().unwrap().name, "Suzuka");
        let wall = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        assert!((wall - f.timestamp_ms).abs() < 60_000, "{}", f.timestamp_ms);
        assert_eq!(f.car(1).unwrap().driver, "Grace");
        assert!(src.extras().is_some());

        // Long silent: the game has gone.
        src.heard = Some(Instant::now() - SILENT - Duration::from_millis(1));
        assert!(matches!(
            src.poll(Duration::ZERO).unwrap(),
            Poll::Disconnected
        ));
        // Lap data with no session packet at all still comes out in the end.
        let mut fresh = UdpSource::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let to = fresh.local_addr().unwrap();
        game.send_to(&s.lap_data(), to).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        assert!(matches!(fresh.poll(Duration::ZERO).unwrap(), Poll::Idle));
        fresh.first = Some(Instant::now() - SETTLE);
        game.send_to(&s.lap_data(), to).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        assert!(matches!(
            fresh.poll(Duration::from_millis(100)).unwrap(),
            Poll::Frame(_)
        ));
    }

    #[test]
    fn addresses() {
        assert_eq!(resolve("127.0.0.1").unwrap().port(), PORT);
        assert_eq!(resolve("0.0.0.0:20778").unwrap().port(), 20778);
        let e = resolve("no such host.invalid").unwrap_err().to_string();
        assert!(e.contains("F1 25"), "{e}");
        // The port is taken: say so.
        let taken = UdpSocket::bind("127.0.0.1:0").unwrap();
        let e = UdpSource::bind(taken.local_addr().unwrap())
            .err()
            .unwrap()
            .to_string();
        assert!(e.contains("cannot listen"), "{e}");
    }
}
