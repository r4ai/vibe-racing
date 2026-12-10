use std::net::TcpListener;
use std::sync::mpsc;

use super::*;
use crate::fake::{self, Car, Gauge, Motion, Npl, Path};
use crate::layout::View;

fn local() -> SocketAddr {
    "127.0.0.1:0".parse().unwrap()
}

fn udp_only() -> LfsSource {
    LfsSource::bind(Addrs {
        outgauge: local(),
        outsim: Some(local()),
        insim: None,
    })
    .unwrap()
}

fn frame(src: &mut LfsSource) -> Box<vr_core::Frame> {
    (0..100)
        .find_map(|_| match src.poll(Duration::from_millis(50)).unwrap() {
            Poll::Frame(f) => Some(f),
            _ => None,
        })
        .expect("a frame")
}

#[test]
fn hello_initialises_insim_and_asks_for_everything() {
    let h = hello();
    assert_eq!(h.len(), 44 + 7 * 4);
    let isi = View::new(&ISI, &h[..44]);
    assert_eq!(isi.i64("Size"), Some(11));
    assert_eq!(isi.i64("Type"), Some(1));
    assert_eq!(isi.i64("ReqI"), Some(1), "asks for IS_VER");
    assert_eq!(isi.i64("UDPPort"), Some(0), "positions over TCP");
    assert_eq!(isi.i64("Flags"), Some(32), "ISF_MCI");
    assert_eq!(isi.i64("InSimVer"), Some(10));
    assert_eq!(isi.i64("Interval"), Some(100));
    assert_eq!(isi.text("Admin"), None);
    assert_eq!(isi.text("IName").as_deref(), Some("vibe-racing"));
    let tinies: Vec<&[u8]> = h[44..].chunks(4).collect();
    let want = [7, 19, 13, 14, 18, 15, 8].map(|subt| [1, 3, 1, subt]);
    assert_eq!(tinies, want.iter().map(|t| &t[..]).collect::<Vec<_>>());
    assert_eq!(tiny_packet(0, 0), [1, 3, 0, 0]);
}

#[test]
fn addresses_for_a_host() {
    let a = Addrs::for_host("127.0.0.1").unwrap();
    assert_eq!(a.outgauge, "127.0.0.1:30000".parse().unwrap());
    assert_eq!(a.outsim, Some("127.0.0.1:30001".parse().unwrap()));
    assert_eq!(a.insim, Some("127.0.0.1:29999".parse().unwrap()));
    let a = Addrs::for_host("192.168.1.20:29998").unwrap();
    assert_eq!(a.outgauge, "0.0.0.0:30000".parse().unwrap());
    assert_eq!(a.outsim, Some("0.0.0.0:30001".parse().unwrap()));
    assert_eq!(a.insim, Some("192.168.1.20:29998".parse().unwrap()));
    let a = Addrs::for_host("[::1]:29999").unwrap();
    assert_eq!(a.outgauge, "[::1]:30000".parse().unwrap());
    let a = Addrs::for_host("[fe80::1]:29999").unwrap();
    assert_eq!(a.outgauge, "[::]:30000".parse().unwrap());
    let e = Addrs::for_host("no such host.invalid")
        .unwrap_err()
        .to_string();
    assert!(e.contains("Live for Speed"), "{e}");
    assert_eq!(
        (OUTGAUGE_PORT, OUTSIM_PORT, INSIM_PORT),
        (30000, 30001, 29999)
    );
}

#[test]
fn outgauge_and_outsim_over_udp() {
    let mut src = udp_only();
    assert_eq!(src.game(), "lfs");
    assert!(src.reconnectable());
    assert!(src.extras().is_none());
    assert!(!src.insim_connected());
    assert_eq!(src.capabilities(), Capabilities::default());
    // Nothing heard: not in a session.
    let t0 = Instant::now();
    assert!(matches!(
        src.poll(Duration::from_millis(30)).unwrap(),
        Poll::Disconnected
    ));
    assert!(t0.elapsed() >= Duration::from_millis(30), "waits it out");

    let game = UdpSocket::bind(local()).unwrap();
    let og = src.outgauge_addr().unwrap();
    let os = src.outsim_addr().unwrap();
    assert_ne!(og, os);
    game.send_to(
        &Motion {
            vel: [0.0, 30.0, 0.0],
            ..Default::default()
        }
        .bytes(),
        os,
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(20));
    // OutSim alone makes no frame, but is heard.
    assert!(matches!(
        src.poll(Duration::from_millis(20)).unwrap(),
        Poll::Idle
    ));
    game.send_to(&Gauge::default().bytes(), og).unwrap();
    let f = frame(&mut src);
    let p = f.player.as_ref().unwrap();
    assert_eq!(p.speed_mps, Some(50.0));
    assert_eq!(p.car.velocity_x_mps, Some(30.0));
    let wall = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    assert!((wall - f.timestamp_ms).abs() < 60_000, "{}", f.timestamp_ms);
    assert!(src.extras().is_some());
    // Either packet on either port.
    game.send_to(
        &Motion {
            vel: [0.0, 20.0, 0.0],
            ..Default::default()
        }
        .bytes(),
        og,
    )
    .unwrap();
    game.send_to(&Gauge::default().bytes(), os).unwrap();
    let f = frame(&mut src);
    assert_eq!(f.player.unwrap().car.velocity_x_mps, Some(20.0));
    // Long silent: the game has gone.
    src.heard = Some(Instant::now() - SILENT - Duration::from_millis(1));
    assert!(matches!(
        src.poll(Duration::ZERO).unwrap(),
        Poll::Disconnected
    ));
    src.heard = Some(Instant::now() - SILENT + Duration::from_millis(500));
    assert!(matches!(src.poll(Duration::ZERO).unwrap(), Poll::Idle));
}

#[test]
fn ports_taken() {
    let taken = UdpSocket::bind(local()).unwrap();
    let e = LfsSource::bind(Addrs {
        outgauge: taken.local_addr().unwrap(),
        outsim: None,
        insim: None,
    })
    .err()
    .unwrap()
    .to_string();
    assert!(e.contains("cannot listen") && e.contains("OutGauge"), "{e}");
    // OutSim's port taken: done without.
    let mut src = LfsSource::bind(Addrs {
        outgauge: local(),
        outsim: Some(taken.local_addr().unwrap()),
        insim: None,
    })
    .unwrap();
    assert_eq!(src.outsim_addr(), None);
    assert!(src.read_udp(true, &mut [0; 64]).unwrap().is_none());
}

/// Reads exactly `n` bytes LFS would receive.
fn take(s: &mut TcpStream, n: usize) -> Vec<u8> {
    let mut b = vec![0; n];
    s.read_exact(&mut b).unwrap();
    b
}

#[test]
fn insim_over_tcp_with_a_fake_lfs() {
    let lfs = TcpListener::bind(local()).unwrap();
    let addr = lfs.local_addr().unwrap();
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let (go, wait) = mpsc::channel::<()>();
    let game = std::thread::spawn(move || {
        let (mut s, _) = lfs.accept().unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        tx.send(take(&mut s, hello().len())).unwrap();
        let mut ada = Npl::new(1, "Ada", "11");
        ada.ptype = 0;
        let mut all = Vec::new();
        for p in [
            fake::ver(),
            fake::sta(1, 5, 0, "BL1", 1),
            fake::rst(1, 5, 0, "BL1", Path::default(), 0),
            ada.bytes(),
            Npl::new(2, "Grace", "").bytes(),
            fake::tiny(3, 0, 0),
        ] {
            all.extend(p);
        }
        // Split mid-packet: the rest comes later.
        let cars = fake::mci(&[
            Car {
                plid: 1,
                node: 110,
                lap: 1,
                position: 2,
                ..Default::default()
            },
            Car {
                plid: 2,
                node: 120,
                lap: 1,
                position: 1,
                ..Default::default()
            },
        ]);
        all.extend(&cars[..10]);
        s.write_all(&all).unwrap();
        // The keep-alive is answered.
        tx.send(take(&mut s, 4)).unwrap();
        std::thread::sleep(Duration::from_millis(30));
        s.write_all(&cars[10..]).unwrap();
        // Two MCI sets at once: one frame each.
        let mut twice = cars.clone();
        twice.extend(&cars);
        s.write_all(&twice).unwrap();
        // The race time is asked for.
        tx.send(take(&mut s, 4)).unwrap();
        wait.recv().unwrap();
        // Nothing more: the clock is asked for once a second, not each time.
        s.set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        let mut extra = [0u8; 64];
        let n = s.read(&mut extra).unwrap_or(0);
        tx.send(extra[..n].to_vec()).unwrap();
        drop(s);
        // Connected again after LFS went away; then broken framing.
        let (mut s, _) = lfs.accept().unwrap();
        tx.send(take(&mut s, hello().len())).unwrap();
        s.write_all(&[0, 3, 0, 0]).unwrap();
        std::thread::sleep(Duration::from_millis(500));
    });

    let mut src = LfsSource::bind(Addrs {
        outgauge: local(),
        outsim: None,
        insim: Some(addr),
    })
    .unwrap();
    assert!(src.insim_connected());
    assert_eq!(src.capabilities(), {
        let mut c = Capabilities::ALL;
        c.fuel = false;
        c.incidents = false;
        c
    });
    assert_eq!(rx.recv().unwrap(), hello());
    let f = frame(&mut src);
    assert_eq!(rx.recv().unwrap(), [1, 3, 0, 0], "keep-alive answered");
    assert_eq!(f.cars.len(), 2);
    assert_eq!(f.player_car_idx, Some(1));
    assert_eq!(f.car(2).unwrap().position, Some(1));
    assert_eq!(f.session.track.as_ref().unwrap().name, "Blackwood");
    let ticks: Vec<u64> = (0..2).map(|_| frame(&mut src).tick).collect();
    assert_eq!(ticks, [f.tick + 1, f.tick + 2]);
    let info = src.extras().unwrap().info.unwrap();
    assert_eq!(info["insim"]["version"]["Product"], "S3");
    // The clock: asked for once a second.
    src.insim.as_mut().unwrap().clock_at = Instant::now() - CLOCK;
    src.upkeep();
    assert_eq!(rx.recv().unwrap(), [1, 3, 1, tiny::GTM]);
    src.upkeep();
    // Open but quiet: nothing to read, back at once.
    assert!(src.read_insim().is_none());
    assert!(src.insim_connected());
    go.send(()).unwrap();
    assert_eq!(rx.recv().unwrap(), Vec::<u8>::new(), "asked once");
    // LFS closes: dropped, and tried again later.
    let t0 = Instant::now();
    while src.insim_connected() && t0.elapsed() < Duration::from_secs(5) {
        let _ = src.poll(Duration::from_millis(20)).unwrap();
    }
    assert!(!src.insim_connected());
    assert!(!src.capabilities().multi_car);
    assert!(src.retry_at > Instant::now() + RETRY - Duration::from_secs(1));
    src.upkeep();
    assert!(!src.insim_connected(), "not yet");
    src.retry_at = Instant::now();
    src.upkeep();
    assert!(src.insim_connected());
    assert_eq!(rx.recv().unwrap(), hello());
    // A zero size cannot be framed: the connection is dropped.
    let t0 = Instant::now();
    while src.insim_connected() && t0.elapsed() < Duration::from_secs(5) {
        let _ = src.poll(Duration::from_millis(20)).unwrap();
    }
    assert!(!src.insim_connected());
    game.join().unwrap();
}

#[test]
fn a_busy_outgauge_does_not_starve_insim() {
    let lfs = TcpListener::bind(local()).unwrap();
    let addr = lfs.local_addr().unwrap();
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let (go, wait) = mpsc::channel::<()>();
    let game = std::thread::spawn(move || {
        let (mut s, _) = lfs.accept().unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        take(&mut s, hello().len());
        s.write_all(&fake::tiny(3, 0, 0)).unwrap();
        wait.recv().unwrap();
        // The keep-alive and the clock request, both from the first poll.
        tx.send(take(&mut s, 8)).unwrap();
    });
    let mut src = LfsSource::bind(Addrs {
        outgauge: local(),
        outsim: None,
        insim: Some(addr),
    })
    .unwrap();
    let og = src.outgauge_addr().unwrap();
    let udp = UdpSocket::bind(local()).unwrap();
    for _ in 0..20 {
        udp.send_to(&Gauge::default().bytes(), og).unwrap();
    }
    std::thread::sleep(Duration::from_millis(50));
    src.insim.as_mut().unwrap().clock_at = Instant::now() - CLOCK;
    assert!(matches!(
        src.poll(Duration::from_millis(50)).unwrap(),
        Poll::Frame(_)
    ));
    go.send(()).unwrap();
    let mut want = tiny_packet(0, tiny::NONE);
    want.extend(tiny_packet(REQI, tiny::GTM));
    assert_eq!(rx.recv().unwrap(), want);
    game.join().unwrap();
}

#[test]
fn no_lfs_listening() {
    // A port nobody listens on: refused at once, tried again later.
    let addr = TcpListener::bind(local()).unwrap().local_addr().unwrap();
    let mut src = LfsSource::bind(Addrs {
        outgauge: local(),
        outsim: None,
        insim: Some(addr),
    })
    .unwrap();
    assert!(!src.insim_connected());
    assert!(src.read_insim().is_none());
    src.retry_at = Instant::now();
    src.upkeep();
    assert!(!src.insim_connected());
    assert!(src.retry_at > Instant::now());
}

#[test]
fn framing() {
    let lfs = TcpListener::bind(local()).unwrap();
    let client = TcpStream::connect(lfs.local_addr().unwrap()).unwrap();
    let mut c = Conn {
        stream: client,
        buf: Vec::new(),
        clock_at: Instant::now(),
    };
    assert_eq!(c.next(), Ok(None));
    c.buf = vec![2, 3, 0, 0, 9, 9, 9];
    assert_eq!(c.next(), Ok(None), "half a packet");
    c.buf.push(9);
    c.buf.extend([1, 3, 0, 0]);
    assert_eq!(c.next(), Ok(Some(vec![2, 3, 0, 0, 9, 9, 9, 9])));
    assert_eq!(c.next(), Ok(Some(vec![1, 3, 0, 0])));
    assert_eq!(c.next(), Ok(None));
    c.buf = vec![0, 1, 2, 3];
    assert_eq!(c.next(), Err(()));
}

#[test]
fn beamng_over_outgauge() {
    assert_eq!(
        udp_addr("127.0.0.1", BEAMNG_PORT).unwrap(),
        "127.0.0.1:4444".parse().unwrap()
    );
    assert_eq!(
        udp_addr("0.0.0.0:4445", BEAMNG_PORT).unwrap(),
        "0.0.0.0:4445".parse().unwrap()
    );
    assert_eq!(
        udp_addr("::1", BEAMNG_PORT).unwrap(),
        "[::1]:4444".parse().unwrap()
    );
    assert!(udp_addr("no such host.invalid", BEAMNG_PORT).is_err());

    let mut src = crate::open_beamng("127.0.0.1:0").unwrap();
    assert_eq!(src.game(), "beamng");
    assert!(!src.insim_connected());
    assert_eq!(src.outsim_addr(), None);
    let og = src.outgauge_addr().unwrap();
    let game = UdpSocket::bind(local()).unwrap();
    // OutSim comes on the OutGauge port too.
    game.send_to(
        &Motion {
            vel: [0.0, 12.0, 0.0],
            ..Default::default()
        }
        .bytes(),
        og,
    )
    .unwrap();
    let g = Gauge {
        car: "beam".into(),
        ..Default::default()
    };
    game.send_to(&g.bytes(), og).unwrap();
    let f = frame(&mut src);
    assert_eq!(f.game, "beamng");
    assert_eq!(f.cars.len(), 1);
    assert_eq!(f.cars[0].car_name, None, "BeamNG's fixed name names no car");
    assert_eq!(f.player.unwrap().car.velocity_x_mps, Some(12.0));

    // The port is taken: told as BeamNG's.
    let Err(SourceError::NotRunning(m)) = LfsSource::beamng(og) else {
        panic!("the port is taken");
    };
    assert!(m.starts_with("BeamNG.drive: cannot listen on UDP"), "{m}");

    // From LFS, the same name is a car's.
    let mut lfs = udp_only();
    game.send_to(&g.bytes(), lfs.outgauge_addr().unwrap())
        .unwrap();
    let f = frame(&mut lfs);
    assert_eq!(f.game, "lfs");
    assert_eq!(f.cars[0].car_name.as_deref(), Some("beam"));
}
