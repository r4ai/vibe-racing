//! Listening and talking to Live for Speed.
//!
//! OutGauge and OutSim come as UDP to ports set in the game's `cfg.txt`;
//! either packet is told by its size, so both may share a port. InSim is a
//! TCP connection to the port the game opens with `/insim 29999`. Only the
//! OutGauge port is required: without the others the frames carry less.

use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use vr_core::{Capabilities, Extras, Poll, SourceError, TelemetrySource};

use crate::convert::{GAME, GAME_BEAMNG, State};
use crate::layout::{HEADER, INSIM_VERSION, ISF_MCI, ISI, Writer, isp, tiny};

/// `OutGauge Port` to set in LFS's `cfg.txt`. LFS has no default (0 is
/// off); 30000 is the port its documentation's examples and most dashboard
/// programs use.
pub const OUTGAUGE_PORT: u16 = 30000;
/// BeamNG.drive's usual OutGauge port.
pub const BEAMNG_PORT: u16 = 4444;
/// `OutSim Port` to set in `cfg.txt`: the one after OutGauge's.
pub const OUTSIM_PORT: u16 = 30001;
/// The InSim port, as opened in LFS with `/insim 29999`, the usual one.
pub const INSIM_PORT: u16 = 29999;
/// `IS_ISI.IName`: how LFS lists this program.
pub const PROGRAM: &str = "vibe-racing";
/// `IS_ISI.Interval`: car positions (`IS_MCI`) ten times a second.
pub const MCI_INTERVAL_MS: u16 = 100;

/// Read at most this many datagrams in one go, so a flood cannot hold the
/// collector.
const MAX_PACKETS: usize = 512;
/// Without OutGauge, OutSim or car positions this long, LFS has left the
/// session.
const SILENT: Duration = Duration::from_secs(5);
/// The largest datagram is an OutSim packet of 280 bytes.
const BUF: usize = 2048;
/// A TCP connection to LFS on another computer may take this long.
const CONNECT: Duration = Duration::from_millis(300);
/// Try InSim again this often while it is closed.
const RETRY: Duration = Duration::from_secs(5);
/// Ask for the race time (`TINY_GTM`) this often.
const CLOCK: Duration = Duration::from_secs(1);
/// The `ReqI` of our requests: any non-zero value.
const REQI: u8 = 1;

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// `IS_TINY` with `ReqI` `reqi`.
pub fn tiny_packet(reqi: u8, subt: u8) -> Vec<u8> {
    let mut w = Writer::new(&HEADER);
    w.set("Size", 1.0)
        .set("Type", f64::from(isp::TINY))
        .set("ReqI", f64::from(reqi))
        .set("SubT", f64::from(subt));
    w.bytes
}

/// The first packets on a new connection: `IS_ISI` (asking for `IS_VER` and
/// `IS_MCI`), then the state, the race, the connections, the players, the
/// grid, the results and the race time.
pub fn hello() -> Vec<u8> {
    let mut w = Writer::new(&ISI);
    w.set("Size", (ISI.size / 4) as f64)
        .set("Type", f64::from(isp::ISI))
        .set("ReqI", f64::from(REQI))
        .set("Flags", f64::from(ISF_MCI))
        .set("InSimVer", f64::from(INSIM_VERSION))
        .set("Interval", f64::from(MCI_INTERVAL_MS))
        .text("IName", PROGRAM);
    let mut out = w.bytes;
    for subt in [
        tiny::SST,
        tiny::RST,
        tiny::NCN,
        tiny::NPL,
        tiny::REO,
        tiny::RES,
        tiny::GTM,
    ] {
        out.extend(tiny_packet(REQI, subt));
    }
    out
}

/// Where to listen and connect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Addrs {
    pub outgauge: SocketAddr,
    pub outsim: Option<SocketAddr>,
    pub insim: Option<SocketAddr>,
}

impl Addrs {
    /// For LFS on `host` (`127.0.0.1`, `192.168.1.20`, `pc:29998`; the port
    /// is InSim's). UDP is heard on the same loopback address, or on every
    /// interface when LFS runs on another computer.
    pub fn for_host(host: &str) -> Result<Self, SourceError> {
        let with_port = if host.contains(':') {
            host.to_string()
        } else {
            format!("{host}:{INSIM_PORT}")
        };
        let insim = with_port
            .to_socket_addrs()
            .map_err(|e| SourceError::NotRunning(format!("Live for Speed: {host}: {e}")))?
            .next()
            .ok_or_else(|| {
                SourceError::NotRunning(format!("Live for Speed: {host}: no address"))
            })?;
        let listen = match insim.ip() {
            ip if ip.is_loopback() => ip,
            IpAddr::V4(_) => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            IpAddr::V6(_) => IpAddr::V6(Ipv6Addr::UNSPECIFIED),
        };
        Ok(Self {
            outgauge: SocketAddr::new(listen, OUTGAUGE_PORT),
            outsim: Some(SocketAddr::new(listen, OUTSIM_PORT)),
            insim: Some(insim),
        })
    }
}

/// `host` or `host:port` to listen on, with `port` when none is given.
pub fn udp_addr(host: &str, port: u16) -> Result<SocketAddr, SourceError> {
    let with_port = if host.parse::<IpAddr>().is_ok_and(|ip| ip.is_ipv6()) {
        format!("[{host}]:{port}")
    } else if host.contains(':') {
        host.to_string()
    } else {
        format!("{host}:{port}")
    };
    with_port
        .to_socket_addrs()
        .map_err(|e| SourceError::NotRunning(format!("{host}: {e}")))?
        .next()
        .ok_or_else(|| SourceError::NotRunning(format!("{host}: no address")))
}

/// An open InSim connection.
struct Conn {
    stream: TcpStream,
    buf: Vec<u8>,
    clock_at: Instant,
}

impl Conn {
    fn open(addr: SocketAddr) -> std::io::Result<Self> {
        let mut stream = TcpStream::connect_timeout(&addr, CONNECT)?;
        stream.set_nodelay(true)?;
        stream.write_all(&hello())?;
        stream.set_nonblocking(true)?;
        Ok(Self {
            stream,
            buf: Vec::new(),
            clock_at: Instant::now(),
        })
    }

    fn send(&mut self, p: &[u8]) -> std::io::Result<()> {
        self.stream.write_all(p)
    }

    /// Reads what has arrived. `Ok(false)`: LFS closed the connection.
    fn fill(&mut self) -> std::io::Result<bool> {
        let mut tmp = [0u8; 4096];
        loop {
            match self.stream.read(&mut tmp) {
                Ok(0) => return Ok(false),
                Ok(n) => self.buf.extend_from_slice(&tmp[..n]),
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(true),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }

    /// The next whole packet. `Size` is the length / 4; a zero size cannot
    /// be framed, so the stream is broken.
    fn next(&mut self) -> Result<Option<Vec<u8>>, ()> {
        let Some(&size) = self.buf.first() else {
            return Ok(None);
        };
        let len = usize::from(size) * 4;
        if len == 0 {
            return Err(());
        }
        if self.buf.len() < len {
            return Ok(None);
        }
        Ok(Some(self.buf.drain(..len).collect()))
    }
}

/// Live for Speed over OutGauge, OutSim and InSim.
pub struct LfsSource {
    og: UdpSocket,
    os: Option<UdpSocket>,
    insim_addr: Option<SocketAddr>,
    insim: Option<Conn>,
    retry_at: Instant,
    state: State,
    heard: Option<Instant>,
}

impl LfsSource {
    /// Listens on the OutGauge port (required) and the OutSim port, and
    /// connects to InSim. Only a taken OutGauge port fails: the others are
    /// tried again or done without.
    pub fn bind(addrs: Addrs) -> Result<Self, SourceError> {
        let og = UdpSocket::bind(addrs.outgauge).map_err(|e| {
            SourceError::NotRunning(format!(
                "Live for Speed: cannot listen on UDP {} for OutGauge: {e}",
                addrs.outgauge
            ))
        })?;
        og.set_nonblocking(true)?;
        let os = addrs
            .outsim
            .and_then(|a| UdpSocket::bind(a).ok())
            .filter(|s| s.set_nonblocking(true).is_ok());
        let mut src = Self {
            og,
            os,
            insim_addr: addrs.insim,
            insim: None,
            retry_at: Instant::now(),
            state: State::default(),
            heard: None,
        };
        src.connect();
        Ok(src)
    }

    /// Listens for BeamNG.drive's OutGauge and OutSim, both on `addr`.
    pub fn beamng(addr: SocketAddr) -> Result<Self, SourceError> {
        let mut src = Self::bind(Addrs {
            outgauge: addr,
            outsim: None,
            insim: None,
        })
        .map_err(|e| match e {
            SourceError::NotRunning(m) => {
                SourceError::NotRunning(m.replace("Live for Speed", "BeamNG.drive"))
            }
            e => e,
        })?;
        src.state.beamng = true;
        Ok(src)
    }

    pub fn outgauge_addr(&self) -> Option<SocketAddr> {
        self.og.local_addr().ok()
    }

    pub fn outsim_addr(&self) -> Option<SocketAddr> {
        self.os.as_ref().and_then(|s| s.local_addr().ok())
    }

    pub fn insim_connected(&self) -> bool {
        self.insim.is_some()
    }

    fn connect(&mut self) {
        let Some(addr) = self.insim_addr else {
            return;
        };
        self.insim = Conn::open(addr).ok();
        self.retry_at = Instant::now() + RETRY;
        self.state.set_insim(self.insim.is_some());
    }

    fn drop_insim(&mut self) {
        self.insim = None;
        self.retry_at = Instant::now() + RETRY;
        self.state.set_insim(false);
    }

    /// Reads one socket. A frame stops the reading.
    fn read_udp(
        &mut self,
        outsim: bool,
        buf: &mut [u8],
    ) -> Result<Option<vr_core::Frame>, SourceError> {
        for _ in 0..MAX_PACKETS {
            let sock = if outsim {
                self.os.as_ref()
            } else {
                Some(&self.og)
            };
            let Some(sock) = sock else {
                return Ok(None);
            };
            let n = match sock.recv(buf) {
                Ok(n) => n,
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(None),
                // Windows reports an earlier send's ICMP error here; not ours.
                Err(e) if e.kind() == ErrorKind::ConnectionReset => continue,
                Err(e) => return Err(e.into()),
            };
            self.heard = Some(Instant::now());
            if let Some(f) = self.state.udp(&buf[..n], now_ms()) {
                return Ok(Some(f));
            }
        }
        Ok(None)
    }

    /// Reads InSim: keep-alives answered, packets passed on. A frame stops
    /// the reading; the rest stays buffered.
    fn read_insim(&mut self) -> Option<vr_core::Frame> {
        let c = self.insim.as_mut()?;
        let mut filled = false;
        loop {
            let p = match c.next() {
                Ok(Some(p)) => p,
                Ok(None) if !filled => {
                    filled = true;
                    match c.fill() {
                        Ok(true) => continue,
                        Ok(false) | Err(_) => break,
                    }
                }
                Ok(None) => return None,
                Err(()) => break,
            };
            let ty = p.get(1).copied();
            if ty == Some(isp::TINY)
                && p.get(3) == Some(&tiny::NONE)
                && c.send(&tiny_packet(0, tiny::NONE)).is_err()
            {
                break;
            }
            if matches!(ty, Some(isp::MCI | isp::NLP)) {
                self.heard = Some(Instant::now());
            }
            if let Some(f) = self.state.insim(&p, now_ms()) {
                return Some(f);
            }
        }
        self.drop_insim();
        None
    }

    /// The race time now and then; InSim again when it is closed.
    fn upkeep(&mut self) {
        match self.insim.as_mut() {
            Some(c) if c.clock_at.elapsed() >= CLOCK => {
                c.clock_at = Instant::now();
                if c.send(&tiny_packet(REQI, tiny::GTM)).is_err() {
                    self.drop_insim();
                }
            }
            Some(_) => {}
            None if Instant::now() >= self.retry_at => self.connect(),
            None => {}
        }
    }
}

impl TelemetrySource for LfsSource {
    fn game(&self) -> &str {
        if self.state.beamng { GAME_BEAMNG } else { GAME }
    }

    fn capabilities(&self) -> Capabilities {
        self.state.capabilities()
    }

    fn extras(&mut self) -> Option<Extras> {
        self.state.extras()
    }

    fn poll(&mut self, timeout: Duration) -> Result<Poll, SourceError> {
        let deadline = Instant::now() + timeout;
        let mut buf = [0u8; BUF];
        loop {
            // Every input is serviced on each pass, so a busy OutGauge
            // stream cannot starve InSim keep-alives or the clock request.
            let gauge = self.read_udp(false, &mut buf)?;
            let motion = self.read_udp(true, &mut buf)?;
            let insim = self.read_insim();
            self.upkeep();
            // The state merges every source; the last frame is the newest.
            if let Some(f) = insim.or(motion).or(gauge) {
                return Ok(Poll::Frame(Box::new(f)));
            }
            if Instant::now() >= deadline {
                return Ok(if self.heard.is_none_or(|t| t.elapsed() > SILENT) {
                    // Not in a session (yet, or any more).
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
#[path = "source/tests.rs"]
mod tests;
