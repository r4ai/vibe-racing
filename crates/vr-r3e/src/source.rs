use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use vr_core::shm::SharedMemory;
use vr_core::{Capabilities, Extras, Poll, SourceError, TelemetrySource};

use crate::GAME;
use crate::convert::{build_frame, channels, in_session, info};
use crate::layout::{Parsed, SHARED, Snapshot, ticks_offset};
use crate::tracker::Tracker;

/// No more than this is passed on (the game writes once a rendered frame).
const MIN_INTERVAL: Duration = Duration::from_micros(16_667);
/// How long to sleep between looks at the tick counter.
const NAP: Duration = Duration::from_millis(2);
/// Copies torn by a write in between before giving up for this poll.
const TRIES: usize = 3;

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Live RaceRoom telemetry over any [`SharedMemory`].
pub struct R3eSource<M: SharedMemory> {
    mem: M,
    tracker: Arc<Mutex<Tracker>>,
    last_ticks: Option<i32>,
    last_frame: Option<Instant>,
    last_data: Vec<u8>,
}

impl<M: SharedMemory> R3eSource<M> {
    pub fn new(mem: M) -> Self {
        Self::with_tracker(mem, Arc::default())
    }

    /// Sources that share `tracker` share what they know of the session.
    pub fn with_tracker(mem: M, tracker: Arc<Mutex<Tracker>>) -> Self {
        Self {
            mem,
            tracker,
            last_ticks: None,
            last_frame: None,
            last_data: Vec::new(),
        }
    }

    /// The physics tick counter, which the game moves on every update.
    fn ticks(&self) -> Result<i32, SourceError> {
        let b = self
            .mem
            .read(ticks_offset(), 4)
            .ok_or_else(|| SourceError::Format("shared memory too small".into()))?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// A copy taken while the tick counter stayed at `ticks`: no update in
    /// between.
    fn copy(&self, ticks: i32) -> Result<Option<Vec<u8>>, SourceError> {
        let data = self
            .mem
            .read_upto(0, SHARED.size)
            .ok_or_else(|| SourceError::Format("shared memory unreadable".into()))?;
        Ok((self.ticks()? == ticks).then_some(data))
    }

    fn frame(&mut self, ticks: i32, data: Vec<u8>) -> Result<Poll, SourceError> {
        let s = match Snapshot::parse(&data) {
            Parsed::Empty => return Ok(Poll::Disconnected),
            Parsed::Unknown(msg) => return Err(SourceError::Unsupported(msg)),
            Parsed::Ok(s) => s,
        };
        if !in_session(&s) {
            return Ok(Poll::Disconnected);
        }
        self.last_ticks = Some(ticks);
        self.last_frame = Some(Instant::now());
        let frame = {
            let mut t = self
                .tracker
                .lock()
                .map_err(|_| SourceError::Format("tracker poisoned".into()))?;
            build_frame(&s, &mut t, now_ms())
        };
        self.last_data = data;
        Ok(Poll::Frame(Box::new(frame)))
    }
}

impl<M: SharedMemory> TelemetrySource for R3eSource<M> {
    fn game(&self) -> &str {
        GAME
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            weather: false,
            ..Capabilities::ALL
        }
    }

    fn extras(&mut self) -> Option<Extras> {
        let Parsed::Ok(s) = Snapshot::parse(&self.last_data) else {
            return None;
        };
        Some(Extras {
            channels: channels(&s),
            info: Some(info(&s)),
            setup: None,
        })
    }

    fn poll(&mut self, timeout: Duration) -> Result<Poll, SourceError> {
        let deadline = Instant::now() + timeout;
        loop {
            let ticks = self.ticks()?;
            let wait = self
                .last_frame
                .map_or(Duration::ZERO, |t| MIN_INTERVAL.saturating_sub(t.elapsed()));
            if Some(ticks) != self.last_ticks && wait.is_zero() {
                for _ in 0..TRIES {
                    let now = self.ticks()?;
                    if let Some(data) = self.copy(now)? {
                        return self.frame(now, data);
                    }
                }
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok(Poll::Idle);
            }
            std::thread::sleep(wait.max(NAP).min(deadline - now));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::testutil;
    use vr_core::layout::Writer;
    use vr_core::shm::MemoryImage;
    use vr_core::{SessionKind, SessionPhase};

    fn race() -> Writer<'static> {
        let mut w = testutil::image();
        w.set("SessionType", 2.0)
            .set("SessionPhase", 5.0)
            .set("SessionIteration", 1.0)
            .set("Player.GameSimulationTime", 120.5)
            .set("Player.GameSimulationTicks", 48_200.0)
            .set("VehicleInfo.SlotId", 4.0)
            .text("TrackName", "Spa-Francorchamps")
            .text("LayoutName", "Grand Prix")
            .set("LayoutLength", 7004.0)
            .set("NumberOfLaps", 12.0)
            .set("FuelLeft", 42.5)
            .set("FuelCapacity", 100.0)
            .set("NumCars", 2.0);
        for (i, slot, name) in [(0, 9, "Leader"), (1, 4, "Me")] {
            let d = |f: &str| format!("DriverData[{i}].{f}");
            w.text(&d("DriverInfo.Name"), name)
                .set(&d("DriverInfo.SlotId"), slot as f64)
                .set(&d("Place"), i as f64 + 1.0)
                .set(&d("CompletedLaps"), 3.0)
                .set(&d("LapDistanceFraction"), 0.5);
        }
        w
    }

    #[test]
    fn reads_frames_from_memory_image() {
        let mut img = race();
        let mem = MemoryImage::new(img.bytes.clone());
        let mut src = R3eSource::new(mem.clone());
        assert_eq!(src.game(), "r3e");
        assert!(src.reconnectable());
        assert!(!src.capabilities().weather);
        assert!(src.capabilities().incidents && src.capabilities().gaps);
        assert_eq!(src.extras(), None, "nothing read yet");

        let before = now_ms();
        let Poll::Frame(f) = src.poll(Duration::ZERO).unwrap() else {
            panic!("expected a frame")
        };
        let after = now_ms();
        assert!(before > 1_600_000_000_000, "wall clock ms: {before}");
        assert!(
            (before..=after).contains(&f.timestamp_ms),
            "{}",
            f.timestamp_ms
        );
        assert_eq!(f.game, "r3e");
        assert_eq!(f.tick, 48_200);
        assert_eq!(f.session.kind, SessionKind::Race);
        assert_eq!(f.session.phase, SessionPhase::Racing);
        assert_eq!(f.session.time_s, 120.5);
        assert_eq!(f.session.laps_remaining, Some(9));
        assert_eq!(f.player_car_idx, Some(4));
        assert_eq!(f.player_car().unwrap().driver, "Me");
        assert_eq!(f.player.as_ref().unwrap().fuel_l, Some(42.5));

        let extras = src.extras().unwrap();
        let value = |n: &str| {
            let c = extras.channels.iter().find(|c| c.name == n);
            c.unwrap_or_else(|| panic!("{n}")).value.clone()
        };
        assert_eq!(value("FuelLeft"), 42.5);
        assert_eq!(value("TrackName"), "Spa-Francorchamps");
        assert_eq!(value("DriverData[1].DriverInfo.Name"), "Me");
        assert_eq!(value("DriverData[*].DriverInfo.Name")[0], "Leader");
        assert_eq!(value("DriverData[*].Place"), serde_json::json!([1, 2]));
        assert!(
            extras.channels.iter().all(|c| !c.name.contains("Unused")),
            "reserved bytes stay out"
        );
        let info = extras.info.unwrap();
        assert_eq!(info["track"], "Spa-Francorchamps");
        assert_eq!(info["version"], "3.5");
        assert_eq!(info["drivers"][1]["slot"], 4);

        // The same tick: nothing new.
        let t0 = Instant::now();
        assert!(matches!(
            src.poll(Duration::from_millis(30)).unwrap(),
            Poll::Idle
        ));
        assert!(t0.elapsed() >= Duration::from_millis(30));
        // A new tick, after the frame interval.
        img.set("Player.GameSimulationTicks", 48_208.0);
        mem.set(img.bytes.clone());
        assert!(matches!(
            src.poll(Duration::from_millis(50)).unwrap(),
            Poll::Frame(_)
        ));
        // No more than 60 a second: the next one waits its turn.
        img.set("Player.GameSimulationTicks", 48_216.0);
        mem.set(img.bytes.clone());
        let t0 = Instant::now();
        assert!(matches!(
            src.poll(Duration::from_millis(100)).unwrap(),
            Poll::Frame(_)
        ));
        assert!(t0.elapsed() >= Duration::from_millis(10));

        // A replay, the menus before a session: no session.
        for (field, v) in [
            ("GameInReplay", 1.0),
            ("ControlType", 3.0),
            ("SessionType", -1.0),
            ("Player.GameSimulationTime", 0.0),
            ("VehicleInfo.SlotId", -1.0),
        ] {
            let mut img = race();
            img.set(field, v);
            let mut src = R3eSource::new(MemoryImage::new(img.bytes.clone()));
            assert!(
                matches!(src.poll(Duration::ZERO).unwrap(), Poll::Disconnected),
                "{field}"
            );
        }
    }

    /// A memory image that changes its tick counter on every read of it,
    /// as if the game wrote all the time.
    struct Busy(Mutex<(Vec<u8>, i32)>);

    impl SharedMemory for Busy {
        fn read(&self, offset: usize, len: usize) -> Option<Vec<u8>> {
            let mut g = self.0.lock().ok()?;
            g.1 += 1;
            let t = g.1.to_le_bytes();
            let at = ticks_offset();
            g.0[at..at + 4].copy_from_slice(&t);
            g.0.get(offset..offset + len).map(<[u8]>::to_vec)
        }
    }

    #[test]
    fn torn_copies_are_dropped() {
        let mut src = R3eSource::new(Busy(Mutex::new((race().bytes, 0))));
        assert!(matches!(
            src.poll(Duration::from_millis(10)).unwrap(),
            Poll::Idle
        ));
        assert_eq!(src.last_ticks, None);
    }

    #[test]
    fn empty_or_unknown_memory() {
        let mem = MemoryImage::new(vec![0; SHARED.size]);
        assert!(matches!(
            R3eSource::new(mem).poll(Duration::ZERO).unwrap(),
            Poll::Disconnected
        ));
        let mut img = race();
        img.set("VersionMajor", 4.0);
        let err = R3eSource::new(MemoryImage::new(img.bytes))
            .poll(Duration::ZERO)
            .unwrap_err();
        assert!(matches!(err, SourceError::Unsupported(_)), "{err}");
        assert!(matches!(
            R3eSource::new(MemoryImage::new(vec![0; 40])).poll(Duration::ZERO),
            Err(SourceError::Format(_))
        ));
    }

    #[test]
    fn a_reopened_source_keeps_the_session() {
        let img = race();
        let mem = MemoryImage::new(img.bytes.clone());
        let tracker = Arc::new(Mutex::new(Tracker::default()));
        let Poll::Frame(f1) = R3eSource::with_tracker(mem.clone(), tracker.clone())
            .poll(Duration::ZERO)
            .unwrap()
        else {
            panic!()
        };
        let Poll::Frame(f2) = R3eSource::with_tracker(mem, tracker)
            .poll(Duration::ZERO)
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(f1.session.session_num, f2.session.session_num);
        assert_eq!(f1.session.uid, f2.session.uid);
    }
}
