//! The live sources: copies of the shared memory that the game did not
//! write into while they were taken, made into frames.

use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::json;
use vr_core::shm::SharedMemory;
use vr_core::{Capabilities, Extras, Poll, SourceError, TelemetrySource};

use crate::convert::{build_frame, channels, game, info};
use crate::layout::{
    Flavor, LMU_OBJECT, LMU_SCORING_INFO, RF2_EXTENDED, RF2_PIT_INFO, RF2_RULES, RF2_SCORING,
    RF2_TELEMETRY, RF2_WEATHER,
};
use crate::rest::Rest;
use crate::snapshot::{Rf2Bytes, Snapshot};
use crate::tracker::Tracker;

/// No more frames than this a second are passed on.
const MIN_INTERVAL: Duration = Duration::from_micros(16_667);
/// How long to sleep between looks at the memory.
const NAP: Duration = Duration::from_millis(2);
/// Copies tried before leaving it to the next look.
const TRIES: usize = 4;
/// The start of a player `TelemInfoV01` that changes every update: `mID`,
/// `mDeltaTime`, `mElapsedTime`.
const TELEM_STAMP: usize = 20;

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// What both sources do with a copy once they have one.
struct Core {
    flavor: Flavor,
    tracker: Arc<Mutex<Tracker>>,
    rest: Option<Rest>,
    last_frame: Option<Instant>,
    tick: u64,
    last: Option<Snapshot>,
}

impl Core {
    fn new(flavor: Flavor, tracker: Arc<Mutex<Tracker>>) -> Self {
        Self {
            flavor,
            tracker,
            rest: None,
            last_frame: None,
            tick: 0,
            last: None,
        }
    }

    fn frame(&mut self, snap: Snapshot) -> Result<Poll, SourceError> {
        let Some(parts) = snap.parts() else {
            return Ok(Poll::Disconnected);
        };
        if parts.vehicles.is_empty() {
            // In the menus.
            return Ok(Poll::Disconnected);
        }
        self.tick += 1;
        self.last_frame = Some(Instant::now());
        let mut frame = {
            let mut t = self
                .tracker
                .lock()
                .map_err(|_| SourceError::Format("tracker poisoned".into()))?;
            build_frame(&parts, &mut t, self.tick, now_ms())
        };
        if let (Some(menu), Some(p)) = (
            self.rest.as_ref().and_then(Rest::menu),
            frame.player.as_mut(),
        ) {
            menu.apply(&mut p.car.pit);
        }
        drop(parts);
        self.last = Some(snap);
        Ok(Poll::Frame(Box::new(frame)))
    }

    /// Until `fresh` gives a new copy, at most `timeout`.
    fn poll(
        &mut self,
        timeout: Duration,
        mut fresh: impl FnMut() -> Result<Option<Snapshot>, SourceError>,
    ) -> Result<Poll, SourceError> {
        let deadline = Instant::now() + timeout;
        loop {
            let wait = self
                .last_frame
                .map_or(Duration::ZERO, |t| MIN_INTERVAL.saturating_sub(t.elapsed()));
            if wait.is_zero()
                && let Some(snap) = fresh()?
            {
                return self.frame(snap);
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok(Poll::Idle);
            }
            std::thread::sleep(wait.max(NAP).min(deadline - now));
        }
    }

    fn extras(&mut self) -> Option<Extras> {
        if let Some(r) = &mut self.rest {
            r.refresh(Instant::now());
        }
        let parts = self.last.as_ref()?.parts()?;
        let mut info = info(&parts);
        if let Some(m) = self.rest.as_ref().and_then(Rest::menu) {
            info["pit_menu"] = m.json();
        }
        if let Some(t) = &parts.player_telem {
            info["virtual_energy"] = json!(t.f64("mVirtualEnergy"));
        }
        Some(Extras {
            channels: channels(&parts),
            info: Some(info),
            setup: None,
        })
    }

    fn capabilities() -> Capabilities {
        Capabilities {
            incidents: false,
            ..Capabilities::ALL
        }
    }
}

/// Le Mans Ultimate's own `LMU_Data` over any [`SharedMemory`].
///
/// The game guards the mapping with a lock in another, writable mapping;
/// this source only reads, so it takes two copies and keeps them when they
/// are the same.
pub struct LmuSource<M: SharedMemory> {
    mem: M,
    /// The game's lock over `mem` (`LMU_SharedMemoryLockData`), watched but
    /// never taken: the mappings are read-only.
    lock: Option<M>,
    core: Core,
    stamp: Option<Vec<u8>>,
}

impl<M: SharedMemory> LmuSource<M> {
    pub fn new(mem: M) -> Self {
        Self::with_tracker(mem, Arc::default())
    }

    /// Sources that share `tracker` share what was learnt about the session.
    pub fn with_tracker(mem: M, tracker: Arc<Mutex<Tracker>>) -> Self {
        Self {
            mem,
            lock: None,
            core: Core::new(Flavor::Lmu, tracker),
            stamp: None,
        }
    }

    /// Also watch the game's lock: copies are kept only while it is free.
    pub fn with_lock(mut self, lock: M) -> Self {
        self.lock = Some(lock);
        self
    }

    /// Also ask the game's REST API (the pit menu).
    pub fn with_rest(mut self, rest: Rest) -> Self {
        self.core.rest = Some(rest);
        self
    }
}

fn at(path: &str) -> usize {
    LMU_OBJECT.locate(path, u32::MAX).map_or(0, |(_, at)| at)
}

/// The bytes that change whenever the game writes: the scoring info (with
/// its clock), the telemetry header and the player's clock.
fn lmu_stamp(mem: &impl SharedMemory) -> Option<Vec<u8>> {
    let mut s = mem.read_upto(at("scoring.scoringInfo"), LMU_SCORING_INFO.size)?;
    let head = mem.read_upto(at("telemetry.activeVehicles"), 3)?;
    let idx = head.get(1).copied().unwrap_or(0);
    s.extend_from_slice(&head);
    if let Some(t) = mem.read_upto(at(&format!("telemetry.telemInfo[{idx}]")), TELEM_STAMP) {
        s.extend(t);
    }
    Some(s)
}

/// `LockData { LONG waiters; LONG busy; }`: the game sets `busy` while
/// it writes.
const LOCK_BUSY_AT: usize = 4;

/// Whether the game is not writing now (no lock watched: as good as free).
fn free(lock: Option<&impl SharedMemory>) -> bool {
    lock.is_none_or(|l| {
        l.read(LOCK_BUSY_AT, 4)
            .and_then(|b| b.try_into().ok())
            .is_some_and(|b| i32::from_le_bytes(b) == 0)
    })
}

/// A whole copy, kept when the lock was free before it, between it and a
/// second copy, and after; and both copies are the same. A write under way
/// during the first copy either still holds the lock or has changed the
/// second.
fn fresh_lmu(
    mem: &impl SharedMemory,
    lock: Option<&impl SharedMemory>,
    last: &mut Option<Vec<u8>>,
) -> Option<Snapshot> {
    let stamp = lmu_stamp(mem);
    if stamp.is_some() && stamp == *last {
        return None;
    }
    for _ in 0..TRIES {
        if !free(lock) {
            continue;
        }
        let a = mem.read_upto(0, LMU_OBJECT.size)?;
        if !free(lock) {
            continue;
        }
        let b = mem.read_upto(0, LMU_OBJECT.size)?;
        if a == b && free(lock) {
            *last = stamp;
            return Some(Snapshot::Lmu(a));
        }
    }
    None
}

impl<M: SharedMemory> TelemetrySource for LmuSource<M> {
    fn game(&self) -> &str {
        game(self.core.flavor)
    }

    fn capabilities(&self) -> Capabilities {
        Core::capabilities()
    }

    fn poll(&mut self, timeout: Duration) -> Result<Poll, SourceError> {
        let Self {
            mem,
            lock,
            core,
            stamp,
        } = self;
        core.poll(timeout, || Ok(fresh_lmu(mem, lock.as_ref(), stamp)))
    }

    fn extras(&mut self) -> Option<Extras> {
        self.core.extras()
    }
}

/// A plugin buffer, mapped or not.
fn version_ok(mem: &impl SharedMemory) -> Option<u32> {
    let b = mem.read(0, 8)?;
    let begin = u32::from_le_bytes(b[0..4].try_into().ok()?);
    let end = u32::from_le_bytes(b[4..8].try_into().ok()?);
    (begin == end).then_some(begin)
}

/// A copy the plugin did not write into: the version block the same and
/// settled before and after.
fn copy(mem: &impl SharedMemory, size: usize) -> Option<(u32, Vec<u8>)> {
    for _ in 0..TRIES {
        let Some(v) = version_ok(mem) else { continue };
        let data = mem.read_upto(0, size)?;
        if version_ok(mem) == Some(v) {
            return Some((v, data));
        }
    }
    None
}

/// The rF2SharedMemoryMapPlugin's buffers.
pub struct Rf2Buffers<M: SharedMemory> {
    pub telemetry: M,
    pub scoring: M,
    pub rules: Option<M>,
    pub extended: Option<M>,
    pub pit_info: Option<M>,
    pub weather: Option<M>,
}

/// rFactor 2 through the rF2SharedMemoryMapPlugin over any [`SharedMemory`].
pub struct Rf2Source<M: SharedMemory> {
    bufs: Rf2Buffers<M>,
    core: Core,
    versions: Option<(u32, u32)>,
}

impl<M: SharedMemory> Rf2Source<M> {
    pub fn new(bufs: Rf2Buffers<M>) -> Self {
        Self::with_tracker(bufs, Arc::default())
    }

    pub fn with_tracker(bufs: Rf2Buffers<M>, tracker: Arc<Mutex<Tracker>>) -> Self {
        Self {
            bufs,
            core: Core::new(Flavor::Rf2, tracker),
            versions: None,
        }
    }
}

fn fresh_rf2<M: SharedMemory>(
    b: &Rf2Buffers<M>,
    last: &mut Option<(u32, u32)>,
) -> Option<Snapshot> {
    let now = (version_ok(&b.telemetry)?, version_ok(&b.scoring)?);
    if Some(now) == *last {
        return None;
    }
    let (tv, telemetry) = copy(&b.telemetry, RF2_TELEMETRY.size)?;
    let (sv, scoring) = copy(&b.scoring, RF2_SCORING.size)?;
    let optional = |m: &Option<M>, size: usize| {
        m.as_ref()
            .and_then(|m| copy(m, size))
            .map_or_else(Vec::new, |(_, d)| d)
    };
    *last = Some((tv, sv));
    Some(Snapshot::Rf2(Rf2Bytes {
        telemetry,
        scoring,
        rules: optional(&b.rules, RF2_RULES.size),
        extended: optional(&b.extended, RF2_EXTENDED.size),
        pit_info: optional(&b.pit_info, RF2_PIT_INFO.size),
        weather: optional(&b.weather, RF2_WEATHER.size),
    }))
}

impl<M: SharedMemory> TelemetrySource for Rf2Source<M> {
    fn game(&self) -> &str {
        game(self.core.flavor)
    }

    fn capabilities(&self) -> Capabilities {
        Core::capabilities()
    }

    fn poll(&mut self, timeout: Duration) -> Result<Poll, SourceError> {
        let Self {
            bufs,
            core,
            versions,
        } = self;
        core.poll(timeout, || Ok(fresh_rf2(bufs, versions)))
    }

    fn extras(&mut self) -> Option<Extras> {
        self.core.extras()
    }
}

/// What one process has learnt about the session, kept when the live
/// source is opened again.
pub(crate) fn shared_tracker() -> Arc<Mutex<Tracker>> {
    static T: OnceLock<Arc<Mutex<Tracker>>> = OnceLock::new();
    T.get_or_init(Arc::default).clone()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use vr_core::layout::Writer;
    use vr_core::shm::MemoryImage;
    use vr_core::{SessionKind, Wetness};

    use super::*;
    use crate::rest::testutil::{Canned, MENU};
    use crate::snapshot::testutil::Image;

    fn race(flavor: Flavor) -> Image {
        let mut img = Image::new(flavor);
        img.info.text("mTrackName", "Monza");
        img.info.set("mSession", 10.0);
        img.info.set("mCurrentET", 100.0);
        img.info.set("mGamePhase", 5.0);
        img.info.set("mLapDist", 5800.0);
        img.info.set("mAvgPathWetness", 0.3);
        for (id, place) in [(4, 1.0), (9, 2.0)] {
            let i = img.add(id);
            let s = &mut img.car(i).scoring;
            s.text("mDriverName", &format!("D{id}"));
            s.set("mPlace", place);
            s.set("mTotalLaps", 2.0);
        }
        img.player = Some(1);
        img.car(1).telem.set("mFuel", 30.0);
        if flavor == Flavor::Lmu {
            img.car(1).telem.set("mVirtualEnergy", 0.62);
        }
        img.car(1).telem.set("mElapsedTime", 100.0);
        img
    }

    fn bytes(img: &Image) -> Vec<u8> {
        match img.snapshot() {
            Snapshot::Lmu(b) => b,
            Snapshot::Rf2(_) => unreachable!(),
        }
    }

    fn frame(p: Poll) -> Box<vr_core::Frame> {
        match p {
            Poll::Frame(f) => f,
            other => panic!("expected a frame, got {other:?}"),
        }
    }

    #[test]
    fn lmu_frames_from_memory() {
        let mut img = race(Flavor::Lmu);
        let mem = MemoryImage::new(bytes(&img));
        let mut src = LmuSource::new(mem.clone());
        assert_eq!(src.game(), "lmu");
        assert!(src.reconnectable());
        assert!(!src.capabilities().incidents && src.capabilities().gaps);
        assert_eq!(src.extras(), None, "nothing read yet");
        let f = frame(src.poll(Duration::ZERO).unwrap());
        assert_eq!((f.game.as_str(), f.tick), ("lmu", 1));
        assert_eq!(f.session.kind, SessionKind::Race);
        assert_eq!(f.player.as_ref().unwrap().fuel_l, Some(30.0));
        assert_eq!(f.weather.unwrap().wetness, Some(Wetness::LightlyWet));

        let x = src.extras().unwrap();
        let value = |n: &str| {
            x.channels
                .iter()
                .find(|c| c.name == n)
                .map(|c| c.value.clone())
        };
        assert_eq!(value("telemInfo.mFuel"), Some(json!(30.0)));
        assert_eq!(value("vehicles.mDriverName"), Some(json!(["D4", "D9"])));
        let info = x.info.clone().unwrap();
        assert_eq!(info["track"], "Monza");
        assert_eq!(info["virtual_energy"].as_f64().unwrap() as f32, 0.62);
        assert!(info.get("pit_menu").is_none());

        // Nothing written since: nothing new, for the whole timeout.
        let t0 = Instant::now();
        assert!(matches!(
            src.poll(Duration::from_millis(30)).unwrap(),
            Poll::Idle
        ));
        assert!(t0.elapsed() >= Duration::from_millis(30));
        // The player's clock moves: a frame.
        img.car(1).telem.set("mElapsedTime", 100.02);
        mem.set(bytes(&img));
        let f = frame(src.poll(Duration::from_millis(100)).unwrap());
        assert_eq!(f.tick, 2);
        // No more than 60 a second: the next one waits its turn.
        img.car(1).telem.set("mElapsedTime", 100.04);
        mem.set(bytes(&img));
        let t0 = Instant::now();
        let f = frame(src.poll(Duration::from_millis(100)).unwrap());
        assert_eq!(f.tick, 3);
        assert!(t0.elapsed() >= Duration::from_millis(10));
        // Back to the menus.
        img.cars.clear();
        img.player = None;
        img.info.set("mCurrentET", 0.0);
        mem.set(bytes(&img));
        assert!(matches!(
            src.poll(Duration::from_millis(50)).unwrap(),
            Poll::Disconnected
        ));
        mem.set(Vec::new());
        assert!(matches!(
            LmuSource::new(mem).poll(Duration::ZERO).unwrap(),
            Poll::Disconnected
        ));
    }

    /// Changes one byte on each of the next `n` whole copies, as a game
    /// writing while they are taken.
    struct Torn {
        img: MemoryImage,
        left: AtomicUsize,
    }

    impl SharedMemory for Torn {
        fn read(&self, offset: usize, len: usize) -> Option<Vec<u8>> {
            let mut b = self.img.read(offset, len)?;
            if len > 1000 {
                let left = self.left.load(Ordering::SeqCst);
                if left > 0 {
                    self.left.store(left - 1, Ordering::SeqCst);
                    b[len - 1] ^= left as u8;
                }
            }
            Some(b)
        }

        fn size(&self) -> Option<usize> {
            self.img.size()
        }
    }

    #[test]
    fn lmu_torn_copies_are_dropped() {
        let img = race(Flavor::Lmu);
        let torn = Torn {
            img: MemoryImage::new(bytes(&img)),
            left: AtomicUsize::new(2 * TRIES),
        };
        let mut src = LmuSource::new(torn);
        assert!(matches!(src.poll(Duration::ZERO).unwrap(), Poll::Idle));
        // Settled: read again, as nothing was kept.
        let f = frame(src.poll(Duration::from_millis(20)).unwrap());
        assert_eq!(f.cars.len(), 2);
        assert_eq!(f.session.flags, [vr_core::Flag::Green]);
    }

    /// The lock's `busy`, one scripted value per look; free once the script
    /// runs out.
    struct Busy(Mutex<std::collections::VecDeque<i32>>);

    impl Busy {
        fn new(script: &[i32]) -> Self {
            Self(Mutex::new(script.iter().copied().collect()))
        }

        fn left(&self) -> usize {
            self.0.lock().unwrap().len()
        }
    }

    impl SharedMemory for Busy {
        fn read(&self, offset: usize, len: usize) -> Option<Vec<u8>> {
            let busy = self.0.lock().unwrap().pop_front().unwrap_or(0);
            let mut b = [0u8; 8];
            b[4..].copy_from_slice(&busy.to_le_bytes());
            b.get(offset..offset + len).map(<[u8]>::to_vec)
        }
    }

    #[test]
    fn lmu_copies_only_while_the_game_is_not_writing() {
        let img = race(Flavor::Lmu);
        let data = bytes(&img);
        let mut last = None;
        // Busy before, between and after the copies, a try each: none kept.
        let lock = Busy::new(&[1, 0, 1, 0, 0, 1, 1]);
        let mem = MemoryImage::new(data.clone());
        assert!(fresh_lmu(&mem, Some(&lock), &mut last).is_none());
        assert_eq!((lock.left(), last.as_ref()), (0, None), "all four tried");
        // Free throughout: kept, with three looks.
        let lock = Busy::new(&[0, 0, 0, 7]);
        let got = fresh_lmu(&mem, Some(&lock), &mut last);
        assert!(matches!(got, Some(Snapshot::Lmu(b)) if b == data));
        assert_eq!(lock.left(), 1, "three looks for one copy");
        assert!(last.is_some());
        // Nothing new since: no copy, no look.
        let lock = Busy::new(&[1]);
        assert!(fresh_lmu(&mem, Some(&lock), &mut last).is_none());
        assert_eq!(lock.left(), 1);
        // Without a lock to watch, two equal copies are enough.
        let mut last = None;
        assert!(fresh_lmu(&mem, None::<&Busy>, &mut last).is_some());
        // A lock too small to tell is not free.
        let tiny = MemoryImage::new(vec![0; 6]);
        assert!(!free(Some(&tiny)));
        assert!(free(Some(&MemoryImage::new(vec![9, 9, 9, 9, 0, 0, 0, 0]))));
        assert!(!free(Some(&MemoryImage::new(vec![0, 0, 0, 0, 1, 0, 0, 0]))));
        assert!(free(None::<&MemoryImage>));

        // Through the source: busy, then free.
        let lock = MemoryImage::new(vec![0, 0, 0, 0, 1, 0, 0, 0]);
        let mut src = LmuSource::new(mem.clone()).with_lock(lock.clone());
        assert!(matches!(src.poll(Duration::ZERO).unwrap(), Poll::Idle));
        lock.set(vec![0; 8]);
        let f = frame(src.poll(Duration::from_millis(20)).unwrap());
        assert_eq!(f.cars.len(), 2);
    }

    #[test]
    fn lmu_pit_menu_from_the_rest_api() {
        let mut img = race(Flavor::Lmu);
        let mem = MemoryImage::new(bytes(&img));
        let canned = Canned::default();
        canned.answer(Some(MENU));
        let mut src = LmuSource::new(mem.clone()).with_rest(Rest::new(Box::new(canned.clone())));
        let f = frame(src.poll(Duration::ZERO).unwrap());
        assert!(
            f.player.unwrap().car.pit.requested.is_empty(),
            "not asked yet"
        );
        let info = src.extras().unwrap().info.unwrap();
        assert_eq!(canned.asked(), 1);
        assert_eq!(info["pit_menu"]["virtual_energy_pct"], 85.0);
        // The game moves on; the next frame carries the menu.
        img.info.set("mCurrentET", 101.0);
        mem.set(bytes(&img));
        let f = frame(src.poll(Duration::from_millis(100)).unwrap());
        let pit = f.player.unwrap().car.pit;
        assert_eq!(pit.requested_fuel_l, Some(50.0));
        assert!(pit.requested.contains(&"lf tyre".to_string()));
    }

    fn rf2_bufs(img: &Image) -> Rf2Buffers<MemoryImage> {
        let Snapshot::Rf2(b) = img.snapshot() else {
            unreachable!()
        };
        let opt = |v: Vec<u8>| (!v.is_empty()).then(|| MemoryImage::new(v));
        Rf2Buffers {
            telemetry: MemoryImage::new(b.telemetry),
            scoring: MemoryImage::new(b.scoring),
            rules: opt(b.rules),
            extended: opt(b.extended),
            pit_info: opt(b.pit_info),
            weather: opt(b.weather),
        }
    }

    fn set_version(m: &MemoryImage, begin: u32, end: u32) {
        let mut b = m.read(0, m.size().unwrap()).unwrap();
        b[0..4].copy_from_slice(&begin.to_le_bytes());
        b[4..8].copy_from_slice(&end.to_le_bytes());
        m.set(b);
    }

    #[test]
    fn rf2_frames_follow_the_version_blocks() {
        let mut img = race(Flavor::Rf2);
        let mut ext = Writer::new(&RF2_EXTENDED);
        ext.set("mCurrentPitSpeedLimit", 16.7);
        img.rf2_extra.extended = ext.bytes;
        let bufs = rf2_bufs(&img);
        let (telemetry, scoring) = (bufs.telemetry.clone(), bufs.scoring.clone());
        let mut src = Rf2Source::new(bufs);
        assert_eq!(src.game(), "rf2");
        let f = frame(src.poll(Duration::ZERO).unwrap());
        assert_eq!(f.game, "rf2");
        assert_eq!(f.player_car_idx, Some(9));
        let limit = f.player.unwrap().car.pit.speed_limit_mps.unwrap();
        assert!((limit - 16.7).abs() < 1e-5);
        assert!(matches!(
            src.poll(Duration::from_millis(20)).unwrap(),
            Poll::Idle
        ));
        // Being written: no copy.
        set_version(&telemetry, 3, 2);
        assert!(matches!(
            src.poll(Duration::from_millis(20)).unwrap(),
            Poll::Idle
        ));
        set_version(&telemetry, 3, 3);
        let f = frame(src.poll(Duration::from_millis(50)).unwrap());
        assert_eq!(f.tick, 2);
        set_version(&scoring, 1, 1);
        frame(src.poll(Duration::from_millis(50)).unwrap());

        let x = src.extras().unwrap();
        assert!(
            x.channels
                .iter()
                .any(|c| c.name == "extended.mCurrentPitSpeedLimit")
        );
        assert!(!x.channels.iter().any(|c| c.name.starts_with("rules.")));
        assert_eq!(x.info.unwrap()["game"], "rf2");
    }

    #[test]
    fn rf2_copy_settles_or_gives_up() {
        let m = MemoryImage::new(vec![0; 16]);
        set_version(&m, 7, 7);
        assert_eq!(copy(&m, 16).map(|(v, d)| (v, d.len())), Some((7, 16)));
        set_version(&m, 8, 7);
        assert_eq!(copy(&m, 16), None);
        assert_eq!(version_ok(&MemoryImage::new(vec![0; 4])), None);
        // Optional buffers that are not settled read as missing.
        let img = race(Flavor::Rf2);
        let mut bufs = rf2_bufs(&img);
        let weather = MemoryImage::new(vec![0; 16]);
        set_version(&weather, 1, 2);
        bufs.weather = Some(weather);
        let mut last = None;
        let Some(Snapshot::Rf2(b)) = fresh_rf2(&bufs, &mut last) else {
            panic!()
        };
        assert!(b.weather.is_empty());
        assert_eq!(last, Some((0, 0)));
        assert_eq!(fresh_rf2(&bufs, &mut last), None, "nothing new");
    }

    #[test]
    fn a_reopened_source_keeps_the_session() {
        let img = race(Flavor::Lmu);
        let mem = MemoryImage::new(bytes(&img));
        let tracker = Arc::new(Mutex::new(Tracker::default()));
        let mut a = LmuSource::with_tracker(mem.clone(), tracker.clone());
        let f1 = frame(a.poll(Duration::ZERO).unwrap());
        let mut b = LmuSource::with_tracker(mem, tracker);
        let f2 = frame(b.poll(Duration::ZERO).unwrap());
        assert_eq!(f1.session.session_num, f2.session.session_num);
        assert_eq!(f1.session.uid, f2.session.uid);
    }

    #[test]
    fn frames_carry_the_wall_clock_and_capabilities() {
        let before = now_ms();
        assert!(before > 1_700_000_000_000, "{before}");
        let img = race(Flavor::Rf2);
        let mut src = Rf2Source::new(rf2_bufs(&img));
        let caps = src.capabilities();
        assert!(caps.gaps && caps.fuel && caps.flags && caps.weather && caps.multi_car);
        assert!(!caps.incidents);
        let f = frame(src.poll(Duration::ZERO).unwrap());
        assert!((before..before + 5_000).contains(&f.timestamp_ms));
    }
}
