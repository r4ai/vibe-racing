//! The three pages (and the broadcast) as a [`TelemetrySource`].

use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use vr_core::shm::SharedMemory;
use vr_core::{Capabilities, Extras, Poll, SourceError, TelemetrySource};

use crate::broadcast::{Client, State};
use crate::convert::{GAME, STATUS_LIVE, STATUS_OFF, STATUS_PAUSE, STATUS_REPLAY, Snapshot};
use crate::layout::{GRAPHICS, PHYSICS, STATIC, is_acc};
use crate::tracker::Tracker;

/// The game writes the pages once per physics step (several hundred a
/// second); no more than this is passed on.
const MIN_INTERVAL: Duration = Duration::from_micros(16_667);
/// How long to sleep between looks at the packet ids.
const NAP: Duration = Duration::from_millis(2);
/// Copies tried before a page counts as torn for this poll.
const TRIES: usize = 4;

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// What one process has learnt about the session, kept when the live
/// source is opened again.
pub fn shared_tracker() -> Arc<Mutex<Tracker>> {
    static T: OnceLock<Arc<Mutex<Tracker>>> = OnceLock::new();
    T.get_or_init(Arc::default).clone()
}

/// The text a page says it is not ACC with.
pub const AC1: &str = "this shared memory is Assetto Corsa's, not Assetto Corsa \
                       Competizione's; use --game ac";

/// The physics and graphics pages' packet ids.
type PacketIds = (i32, i32);

/// Live ACC telemetry over any [`SharedMemory`].
pub struct AccSource<M: SharedMemory> {
    physics: M,
    graphics: M,
    statics: M,
    udp: Option<Client>,
    tracker: Arc<Mutex<Tracker>>,
    clock: fn() -> i64,
    last_ids: Option<(i32, i32)>,
    last_frame: Option<Instant>,
    last: Option<Snapshot>,
    last_ms: i64,
    tick: u64,
}

fn id(b: &[u8]) -> Option<i32> {
    Some(i32::from_le_bytes(b.get(..4)?.try_into().ok()?))
}

impl<M: SharedMemory> AccSource<M> {
    pub fn new(physics: M, graphics: M, statics: M) -> Self {
        Self::with_tracker(physics, graphics, statics, Arc::default())
    }

    /// Sources that share `tracker` share the session clock and what was
    /// learnt about the track.
    pub fn with_tracker(physics: M, graphics: M, statics: M, tracker: Arc<Mutex<Tracker>>) -> Self {
        Self {
            physics,
            graphics,
            statics,
            udp: None,
            tracker,
            clock: now_ms,
            last_ids: None,
            last_frame: None,
            last: None,
            last_ms: 0,
            tick: 0,
        }
    }

    /// Take in what the broadcasting interface tells, too.
    pub fn with_broadcast(mut self, client: Client) -> Self {
        self.udp = Some(client);
        self
    }

    /// The wall clock, for tests.
    pub fn with_clock(mut self, clock: fn() -> i64) -> Self {
        self.clock = clock;
        self
    }

    /// What the broadcast has told so far.
    pub fn broadcast(&self) -> Option<&State> {
        self.udp.as_ref().map(|c| &c.state)
    }

    /// A page copied while its packet id stayed the same, and that id.
    fn copy(mem: &M, size: usize) -> Result<Option<(i32, Vec<u8>)>, SourceError> {
        for _ in 0..TRIES {
            let data = mem
                .read_upto(0, size)
                .filter(|d| d.len() >= 4)
                .ok_or_else(|| SourceError::Format("ACC shared memory too small".into()))?;
            let before = id(&data);
            if before.is_some() && mem.read(0, 4).as_deref().and_then(id) == before {
                return Ok(before.map(|i| (i, data)));
            }
        }
        Ok(None)
    }

    /// The pages, each untorn, or `None` when the game kept writing.
    fn snapshot(&self) -> Result<Option<(PacketIds, Snapshot)>, SourceError> {
        let Some((p_id, physics)) = Self::copy(&self.physics, PHYSICS.size)? else {
            return Ok(None);
        };
        let Some((g_id, graphics)) = Self::copy(&self.graphics, GRAPHICS.size)? else {
            return Ok(None);
        };
        let statics = self.statics.read_upto(0, STATIC.size).unwrap_or_default();
        Ok(Some((
            (p_id, g_id),
            Snapshot {
                physics,
                graphics,
                statics,
            },
        )))
    }

    fn frame(&mut self, ids: (i32, i32), snap: Snapshot) -> Result<Poll, SourceError> {
        if is_acc(&snap.statics) == Some(false) {
            return Err(SourceError::NotRunning(AC1.into()));
        }
        let now = (self.clock)();
        if let Some(c) = &mut self.udp {
            c.pump(now);
        }
        match snap.graphics().i32("status") {
            Some(STATUS_LIVE) => {}
            // In a replay or the menu of a pause: nothing is driven.
            Some(STATUS_REPLAY | STATUS_PAUSE) => {
                self.last_ids = Some(ids);
                self.last = Some(snap);
                self.last_ms = now;
                return Ok(Poll::Idle);
            }
            Some(STATUS_OFF) | None | Some(_) => {
                self.last_ids = Some(ids);
                return Ok(Poll::Disconnected);
            }
        }
        self.last_ids = Some(ids);
        self.last_frame = Some(Instant::now());
        self.tick += 1;
        let frame = {
            let mut t = self
                .tracker
                .lock()
                .map_err(|_| SourceError::Format("tracker poisoned".into()))?;
            crate::convert::build_frame(&snap, self.broadcast(), &mut t, self.tick, now)
        };
        self.last = Some(snap);
        self.last_ms = now;
        Ok(Poll::Frame(Box::new(frame)))
    }

    fn info(&self, snap: &Snapshot) -> Value {
        json!({
            "static": Value::Object(snap.statics().object()),
            "broadcast": self.broadcast().map(|s| s.info(self.last_ms)),
        })
    }
}

impl<M: SharedMemory> TelemetrySource for AccSource<M> {
    fn game(&self) -> &str {
        GAME
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            // ACC counts no incident points.
            incidents: false,
            ..Capabilities::ALL
        }
    }

    fn extras(&mut self) -> Option<Extras> {
        let snap = self.last.as_ref()?;
        Some(Extras {
            channels: snap.channels(),
            info: Some(self.info(snap)),
            setup: None,
        })
    }

    fn poll(&mut self, timeout: Duration) -> Result<Poll, SourceError> {
        let deadline = Instant::now() + timeout;
        loop {
            let wait = self
                .last_frame
                .map_or(Duration::ZERO, |t| MIN_INTERVAL.saturating_sub(t.elapsed()));
            if wait.is_zero()
                && let Some((ids, snap)) = self.snapshot()?
            {
                // The game writes 0 before it has started a session.
                if ids == (0, 0) && self.last_ids.is_none() {
                    return Ok(Poll::Disconnected);
                }
                if Some(ids) != self.last_ids {
                    return self.frame(ids, snap);
                }
                // Not written since: the game is gone or paused, or the
                // session is over.
                if snap.graphics().i32("status") == Some(STATUS_OFF) {
                    return Ok(Poll::Disconnected);
                }
            }
            let now = Instant::now();
            if now >= deadline {
                if let Some(c) = &mut self.udp {
                    c.pump((self.clock)());
                }
                return Ok(Poll::Idle);
            }
            std::thread::sleep(wait.max(NAP).min(deadline - now));
        }
    }
}

#[cfg(test)]
mod tests {
    use vr_core::layout::Writer;
    use vr_core::shm::MemoryImage;

    use super::*;
    use crate::convert::testutil::pages;

    struct Torn {
        page: MemoryImage,
        reads: std::sync::atomic::AtomicUsize,
    }

    impl SharedMemory for Torn {
        fn read(&self, offset: usize, len: usize) -> Option<Vec<u8>> {
            let n = self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            // Every second read sees the game one packet further.
            let mut b = self.page.read(offset, len)?;
            if n % 2 == 1 && offset == 0 && b.len() >= 4 {
                b[..4].copy_from_slice(&(1_000 + n as i32).to_le_bytes());
            }
            Some(b)
        }

        fn size(&self) -> Option<usize> {
            self.page.size()
        }
    }

    fn images(
        p: &Writer<'_>,
        g: &Writer<'_>,
        s: &Writer<'_>,
    ) -> (MemoryImage, MemoryImage, MemoryImage) {
        (
            MemoryImage::new(p.bytes.clone()),
            MemoryImage::new(g.bytes.clone()),
            MemoryImage::new(s.bytes.clone()),
        )
    }

    fn source(m: &(MemoryImage, MemoryImage, MemoryImage)) -> AccSource<MemoryImage> {
        AccSource::new(m.0.clone(), m.1.clone(), m.2.clone()).with_clock(|| 1_000)
    }

    #[test]
    fn a_frame_per_new_packet() {
        let (p, mut g, s) = pages();
        let m = images(&p, &g, &s);
        let mut src = source(&m);
        assert_eq!(src.game(), "acc");
        assert!(src.reconnectable());
        assert!(!src.capabilities().incidents);
        assert!(src.capabilities().multi_car);
        assert!(src.extras().is_none(), "nothing read yet");
        let Poll::Frame(f) = src.poll(Duration::ZERO).unwrap() else {
            panic!("no frame")
        };
        assert_eq!((f.game.as_str(), f.tick), ("acc", 1));
        // Not written since: idle.
        assert!(matches!(src.poll(Duration::ZERO).unwrap(), Poll::Idle));
        g.set("packetId", 51.0);
        m.1.set(g.bytes.clone());
        src.last_frame = None;
        let Poll::Frame(f) = src.poll(Duration::from_millis(50)).unwrap() else {
            panic!("no frame")
        };
        assert_eq!(f.tick, 2);
    }

    #[test]
    fn frames_no_faster_than_60_a_second() {
        let (p, mut g, s) = pages();
        let m = images(&p, &g, &s);
        let mut src = source(&m);
        assert!(matches!(src.poll(Duration::ZERO).unwrap(), Poll::Frame(_)));
        g.set("packetId", 51.0);
        m.1.set(g.bytes.clone());
        assert!(matches!(src.poll(Duration::ZERO).unwrap(), Poll::Idle));
        let t = Instant::now();
        assert!(matches!(
            src.poll(Duration::from_millis(100)).unwrap(),
            Poll::Frame(_)
        ));
        assert!(t.elapsed() >= Duration::from_millis(10));
    }

    #[test]
    fn torn_pages_are_not_passed_on() {
        let (p, g, s) = pages();
        let torn = Torn {
            page: MemoryImage::new(g.bytes.clone()),
            reads: 0.into(),
        };
        assert!(matches!(
            AccSource::<Torn>::copy(&torn, GRAPHICS.size),
            Ok(None)
        ));
        // Once the game stops between the two reads, the copy is good.
        let whole = MemoryImage::new(g.bytes.clone());
        let (id, data) = AccSource::<MemoryImage>::copy(&whole, GRAPHICS.size)
            .unwrap()
            .unwrap();
        assert_eq!((id, data.len()), (50, GRAPHICS.size));
        let small = MemoryImage::new(vec![1, 2]);
        assert!(AccSource::<MemoryImage>::copy(&small, 4).is_err());
        let _ = (p, s);
    }

    #[test]
    fn status_off_replay_pause() {
        let (p, mut g, s) = pages();
        g.set("status", f64::from(STATUS_OFF));
        let m = images(&p, &g, &s);
        let mut src = source(&m);
        assert!(matches!(
            src.poll(Duration::ZERO).unwrap(),
            Poll::Disconnected
        ));
        // Still off and not written: still gone.
        assert!(matches!(
            src.poll(Duration::ZERO).unwrap(),
            Poll::Disconnected
        ));
        for status in [STATUS_REPLAY, STATUS_PAUSE] {
            g.set("status", f64::from(status))
                .set("packetId", f64::from(60 + status));
            m.1.set(g.bytes.clone());
            assert!(matches!(src.poll(Duration::ZERO).unwrap(), Poll::Idle));
        }
        assert!(src.extras().is_some(), "the pages of the pause");
        g.set("status", f64::from(STATUS_LIVE))
            .set("packetId", 70.0);
        m.1.set(g.bytes.clone());
        assert!(matches!(src.poll(Duration::ZERO).unwrap(), Poll::Frame(_)));

        // Nothing written yet.
        let blank = (
            MemoryImage::new(vec![0; PHYSICS.size]),
            MemoryImage::new(vec![0; GRAPHICS.size]),
            MemoryImage::new(vec![0; STATIC.size]),
        );
        let mut src = source(&blank);
        assert!(matches!(
            src.poll(Duration::ZERO).unwrap(),
            Poll::Disconnected
        ));
    }

    #[test]
    fn assetto_corsa_1_is_refused() {
        let (p, g, mut s) = pages();
        s.text("smVersion", "1.7");
        let m = images(&p, &g, &s);
        let err = source(&m).poll(Duration::ZERO).unwrap_err();
        assert!(
            matches!(&err, SourceError::NotRunning(m) if m.contains("--game ac")),
            "{err}"
        );
    }

    #[test]
    fn extras_name_every_value() {
        let (p, g, s) = pages();
        let m = images(&p, &g, &s);
        let mut src = source(&m);
        src.poll(Duration::ZERO).unwrap();
        let x = src.extras().unwrap();
        let get = |n: &str| x.channels.iter().find(|c| c.name == n).map(|c| &c.value);
        assert_eq!(get("graphics.status"), Some(&json!(2)));
        assert_eq!(get("physics.fuel"), Some(&json!(31.5)));
        assert_eq!(get("static.track"), Some(&json!("monza")));
        let info = x.info.unwrap();
        assert_eq!(info["static"]["maxFuel"], json!(120.0));
        assert_eq!(info["broadcast"], Value::Null);
        assert!(x.setup.is_none());
    }

    #[test]
    fn the_wall_clock_is_unix_milliseconds() {
        // After 2023-11-14 and before 2286.
        let t = now_ms();
        assert!(t > 1_700_000_000_000 && t < 10_000_000_000_000, "{t}");
    }

    #[test]
    fn the_tracker_outlives_the_source() {
        let (p, g, s) = pages();
        let m = images(&p, &g, &s);
        let t = Arc::new(Mutex::new(Tracker::default()));
        let mut a = AccSource::with_tracker(m.0.clone(), m.1.clone(), m.2.clone(), t.clone())
            .with_clock(|| 1_000);
        assert!(matches!(a.poll(Duration::ZERO).unwrap(), Poll::Frame(_)));
        drop(a);
        let mut b =
            AccSource::with_tracker(m.0.clone(), m.1.clone(), m.2.clone(), t).with_clock(|| 1_500);
        let Poll::Frame(f) = b.poll(Duration::ZERO).unwrap() else {
            panic!("no frame")
        };
        assert_eq!((f.session.session_num, f.session.time_s), (0, 0.5));
        assert!(Arc::ptr_eq(&shared_tracker(), &shared_tracker()));
    }
}
