use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tokio::sync::broadcast;
use vr_core::{Poll, SourceError, SourceFactory};
use vr_engine::{Event, LapTrace, SessionRecord, SharedState};
use vr_replay::Recorder;

use crate::SessionStore;

pub struct CollectorConfig {
    pub record: Option<(PathBuf, f64)>,
    pub poll_timeout: Duration,
    pub retry_delay: Duration,
    /// Where sessions are kept; `None` keeps nothing.
    pub sessions: Option<SessionStore>,
    /// How often the session in progress is saved.
    pub save_every: Duration,
    /// A live game that sends nothing for this long is opened again.
    pub stall: Duration,
}

impl Default for CollectorConfig {
    fn default() -> Self {
        Self {
            record: None,
            poll_timeout: Duration::from_millis(250),
            retry_delay: Duration::from_secs(2),
            sessions: None,
            save_every: Duration::from_secs(30),
            stall: Duration::from_secs(3),
        }
    }
}

/// Run `factory`'s source in a background thread, feeding `state` and
/// publishing new events on `events`. Reconnects to live games; stops at the
/// end of finite replays. Set `stop` to end the loop.
pub fn spawn_collector(
    mut factory: SourceFactory,
    state: SharedState,
    events: broadcast::Sender<Event>,
    cfg: CollectorConfig,
    stop: Arc<AtomicBool>,
) -> std::io::Result<JoinHandle<()>> {
    let mut recorder = match &cfg.record {
        Some((path, hz)) => Some(Recorder::create(path, *hz)?),
        None => None,
    };
    std::thread::Builder::new()
        .name("vr-collector".into())
        .spawn(move || {
            let mut warned = false;
            let mut place = None;
            while !stop.load(Ordering::Relaxed) {
                let mut src = match factory() {
                    Ok(s) => s,
                    Err(e) => {
                        if !warned {
                            tracing::warn!("waiting for game: {e}");
                            warned = true;
                        }
                        set_connected(&state, false);
                        if matches!(
                            e,
                            SourceError::Unsupported(_)
                                | SourceError::Io(_)
                                | SourceError::Format(_)
                        ) {
                            tracing::error!("source cannot be opened: {e}");
                            return;
                        }
                        sleep_unless(&stop, cfg.retry_delay);
                        continue;
                    }
                };
                warned = false;
                tracing::info!("connected to {}", src.game());
                if let Ok(mut st) = state.write() {
                    st.set_source(src.game(), src.capabilities());
                }
                // Everything driven, for questions asked later (`lake`).
                // Written on a thread of its own: the frames never wait on the disk.
                let mut lake =
                    cfg.sessions
                        .as_ref()
                        .and_then(|_| match crate::lake::Writer::new() {
                            Ok(w) => Some(LakeWorker::spawn(w)),
                            Err(e) => {
                                tracing::warn!("telemetry is not kept: {e:#}");
                                None
                            }
                        });
                let mut session_id: Option<String> = None;
                let mut last_frame = Instant::now();
                let mut last_extras: Option<Instant> = None;
                let mut last_save = Instant::now();
                while !stop.load(Ordering::Relaxed) {
                    match src.poll(cfg.poll_timeout) {
                        Ok(Poll::Frame(f)) => {
                            last_frame = Instant::now();
                            if let Some(r) = recorder.as_mut()
                                && let Err(e) = r.record(&f)
                            {
                                tracing::error!("recording failed, disabling: {e}");
                                recorder = None;
                            }
                            // Copied outside the lock: queries must not wait.
                            let extras = last_extras
                                .is_none_or(|t| t.elapsed() >= EXTRAS_EVERY)
                                .then(|| src.extras())
                                .flatten();
                            if let Some(l) = lake.as_mut() {
                                l.push((*f).clone());
                                if let Some(e) = &extras {
                                    l.channels(f.session.time_s, e.channels.clone());
                                }
                            }
                            let (new_events, finished, laps, at) = match state.write() {
                                Ok(mut st) => {
                                    let before = st.event_log().last_seq();
                                    st.ingest(*f);
                                    // Ended sessions keep their own extras.
                                    let finished = st.take_finished();
                                    let at = st.track_and_car();
                                    if let Some(e) = extras {
                                        last_extras = Some(Instant::now());
                                        st.set_extras(e);
                                    }
                                    let laps = st.take_traces();
                                    let events = st.event_log().since(before, usize::MAX);
                                    (events, finished, laps, at)
                                }
                                Err(_) => return,
                            };
                            for e in new_events {
                                tracing::info!("event: {}", e.text);
                                let _ = events.send(e);
                            }
                            if at.is_some() && at != place {
                                place = at;
                                if let (Some(p), Some(s)) = (place.clone(), &cfg.sessions) {
                                    recall_pit_loss(s.clone(), p, state.clone());
                                    recall_corners(s, &state);
                                }
                            }
                            if let Some(store) = &cfg.sessions {
                                for r in finished {
                                    let id = keep(store, r);
                                    // What was collected belongs to the session that ended.
                                    if let (Some(l), Some(id)) = (lake.as_mut(), id.as_deref()) {
                                        l.flush(store, id);
                                        l.seal(store, id);
                                    }
                                    session_id = None;
                                }
                                if last_save.elapsed() >= cfg.save_every || !laps.is_empty() {
                                    last_save = Instant::now();
                                    let id = keep_current(store, &state);
                                    if id.is_some() {
                                        session_id = id.clone();
                                    }
                                    let track = place.as_ref().map(|a| a.0.clone());
                                    for lap in laps {
                                        keep_lap(store, id.as_deref(), &lap);
                                        if let (Some(l), Some(id)) = (lake.as_mut(), id.as_deref())
                                        {
                                            l.lap(store, id, lap, track.clone());
                                        }
                                    }
                                }
                                if let (Some(l), Some(id)) = (lake.as_mut(), session_id.as_deref())
                                    && l.due()
                                {
                                    l.flush(store, id);
                                }
                            }
                        }
                        // E.g. the game replaced its shared memory.
                        Ok(Poll::Idle)
                            if src.reconnectable() && last_frame.elapsed() >= cfg.stall =>
                        {
                            tracing::warn!("no telemetry for a while; opening it again");
                            break;
                        }
                        Ok(Poll::Idle) => {}
                        Ok(Poll::Disconnected) => break,
                        Err(e) => {
                            tracing::warn!("telemetry error: {e}");
                            break;
                        }
                    }
                }
                set_connected(&state, false);
                if let Some(store) = &cfg.sessions {
                    let id = keep_current(store, &state).or(session_id.take());
                    if let (Some(l), Some(id)) = (lake.as_mut(), id.as_deref()) {
                        l.flush(store, id);
                        // Connected again, the same session goes on in new files.
                        l.seal(store, id);
                    }
                }
                // All written before connecting again.
                drop(lake);
                if let Some(r) = recorder.as_mut() {
                    let _ = r.flush();
                }
                if !src.reconnectable() {
                    tracing::info!("{} stream ended; still serving the final state", src.game());
                    return;
                }
                tracing::info!("disconnected from {}; retrying", src.game());
                sleep_unless(&stop, cfg.retry_delay);
            }
        })
}

/// How often the values that are not in every frame are refreshed.
const EXTRAS_EVERY: Duration = Duration::from_secs(1);

/// Saves a session and returns its id.
fn keep(store: &SessionStore, r: SessionRecord) -> Option<String> {
    match store.save(r) {
        Ok(id) => Some(id),
        Err(e) => {
            tracing::warn!("session not saved: {e:#}");
            None
        }
    }
}

/// What stops cost on the track in earlier sessions. Reads them all: not on
/// the thread the telemetry arrives on.
fn recall_pit_loss(store: SessionStore, place: (String, String), state: SharedState) {
    std::thread::spawn(move || {
        let loss = store.pit_loss(&place.0, &place.1);
        if let Ok(mut st) = state.write() {
            st.set_prior_pit_loss(loss);
        }
    });
}

/// The corners read off the track's laps in earlier sessions, for the
/// race engineer to name them on a track with none written.
/// A folder read once a track: on the thread the telemetry arrives on.
/// Whether any were.
fn recall_corners(store: &SessionStore, state: &SharedState) -> bool {
    let track = state.read().ok().and_then(|st| {
        let t = st.frame()?.session.track.clone()?;
        Some((
            format!("{} {}", t.name, t.config.as_deref().unwrap_or_default()),
            t.length_m?,
        ))
    });
    track.is_some_and(|(name, length)| store.learn_corners(&name, length))
}

/// The lake's writer on a thread of its own, given its work in order. Dropped,
/// it finishes what it was given.
struct LakeWorker {
    jobs: Option<std::sync::mpsc::Sender<LakeJob>>,
    thread: Option<JoinHandle<()>>,
    /// Frames given since the last write, when that was, and how often.
    pending: bool,
    last_flush: Instant,
    every: Duration,
}

enum LakeJob {
    Frame(Box<vr_core::Frame>),
    Channels(f64, Vec<vr_core::Channel>),
    Flush(PathBuf, String),
    Seal(PathBuf, String),
    Lap(PathBuf, String, Box<LapTrace>, Option<String>),
}

impl LakeWorker {
    fn spawn(mut w: crate::lake::Writer) -> Self {
        let (tx, rx) = std::sync::mpsc::channel::<LakeJob>();
        let thread = std::thread::Builder::new()
            .name("vr-lake".into())
            .spawn(move || {
                for job in rx {
                    match job {
                        LakeJob::Frame(f) => w.push(&f),
                        LakeJob::Channels(t, c) => w.channels(t, &c),
                        LakeJob::Flush(dir, id) => {
                            if let Err(e) = w.flush(&dir, &id) {
                                tracing::warn!("telemetry not kept: {e:#}");
                            }
                        }
                        LakeJob::Seal(dir, id) => {
                            if let Err(e) = w.seal(&dir, &id) {
                                tracing::warn!("telemetry not sealed: {e:#}");
                            }
                        }
                        LakeJob::Lap(dir, id, lap, track) => {
                            if let Err(e) = w.lap(&dir, &id, &lap, track.as_deref()) {
                                tracing::warn!("corners not kept: {e:#}");
                            }
                        }
                    }
                }
            })
            .ok();
        if thread.is_none() {
            tracing::warn!("telemetry is not kept: no thread to write it");
        }
        Self {
            jobs: thread.is_some().then_some(tx),
            thread,
            pending: false,
            last_flush: Instant::now(),
            every: crate::lake::FLUSH_EVERY,
        }
    }

    fn send(&self, job: LakeJob) {
        if let Some(tx) = &self.jobs {
            let _ = tx.send(job);
        }
    }

    fn push(&mut self, f: vr_core::Frame) {
        self.pending = true;
        self.send(LakeJob::Frame(Box::new(f)));
    }

    fn channels(&mut self, t: f64, c: Vec<vr_core::Channel>) {
        self.send(LakeJob::Channels(t, c));
    }

    /// Time to write what was collected.
    fn due(&self) -> bool {
        self.pending && self.last_flush.elapsed() >= self.every
    }

    fn flush(&mut self, store: &SessionStore, id: &str) {
        self.pending = false;
        self.last_flush = Instant::now();
        self.send(LakeJob::Flush(store.dir().to_path_buf(), id.to_string()));
    }

    /// The session's files written once more, as small as they go.
    fn seal(&mut self, store: &SessionStore, id: &str) {
        self.send(LakeJob::Seal(store.dir().to_path_buf(), id.to_string()));
    }

    fn lap(&mut self, store: &SessionStore, id: &str, lap: LapTrace, track: Option<String>) {
        self.send(LakeJob::Lap(
            store.dir().to_path_buf(),
            id.to_string(),
            Box::new(lap),
            track,
        ));
    }
}

impl Drop for LakeWorker {
    fn drop(&mut self) {
        self.jobs = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn keep_lap(store: &SessionStore, id: Option<&str>, lap: &LapTrace) {
    if let Some(id) = id
        && let Err(e) = store.save_trace(id, lap)
    {
        tracing::warn!("lap not saved: {e:#}");
    }
}

fn keep_current(store: &SessionStore, state: &SharedState) -> Option<String> {
    let record = state.read().ok().and_then(|st| SessionRecord::of(&st));
    keep(store, record?)
}

fn set_connected(state: &SharedState, c: bool) {
    if let Ok(mut st) = state.write() {
        st.set_connected(c);
    }
}

fn sleep_unless(stop: &AtomicBool, d: Duration) {
    let step = Duration::from_millis(100);
    let mut left = d;
    while !stop.load(Ordering::Relaxed) && !left.is_zero() {
        let s = left.min(step);
        std::thread::sleep(s);
        left -= s;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> vr_core::Frame {
        vr_replay::synth_frames(Default::default(), Some(1.0))
            .pop()
            .unwrap()
    }

    #[test]
    fn corners_kept_for_a_track_are_named_live() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::new(dir.path());
        let mut f = frame();
        f.session.track = Some(vr_core::TrackInfo {
            name: "Recall Park".into(),
            config: Some("Full".into()),
            length_m: Some(3604.0),
            sectors: Vec::new(),
        });
        let mut st = vr_engine::RaceState::new(
            "synthetic",
            vr_engine::SourceKind::Synthetic,
            vr_core::Capabilities::ALL,
        );
        st.ingest(f.clone());
        let state: SharedState = std::sync::Arc::new(std::sync::RwLock::new(st));
        assert!(!recall_corners(&store, &state), "nothing kept");
        // Kept from a session, its name as the record has it and the
        // length read off its laps.
        std::fs::create_dir_all(store.tracks_dir()).unwrap();
        std::fs::write(
            store
                .tracks_dir()
                .join(vr_engine::tracks::file_name("Recall Park - Full", 3600.0)),
            "T1\t0.1000\t0.2000\n",
        )
        .unwrap();
        assert!(recall_corners(&store, &state));
        let t = f.session.track.as_ref().unwrap();
        let named = vr_engine::tracks::of_track(t).unwrap();
        assert_eq!(named[0].name, "T1");
        assert!(!recall_corners(&store, &state), "known now");
    }

    #[test]
    fn the_lake_is_written_when_due_and_finished_when_let_go() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::new(dir.path());
        let mut l = LakeWorker::spawn(crate::lake::Writer::new().unwrap());
        l.every = Duration::ZERO;
        assert!(!l.due(), "nothing collected");
        l.push(frame());
        assert!(l.due());
        l.flush(&store, "s1");
        l.seal(&store, "s1");
        assert!(!l.due(), "just written");
        l.push(frame());
        l.every = Duration::from_secs(3600);
        assert!(!l.due(), "not yet time");
        // A lap that slows for one corner: its corners are kept too.
        let n = vr_engine::TRACE_POINTS;
        let v = |i: usize| {
            let x = (i as f64 / n as f64 - 0.5) / 0.02;
            250.0 - 150.0 * (-x * x).exp()
        };
        let mut lap = LapTrace {
            lap: 2,
            length_m: 5000.0,
            ..Default::default()
        };
        let mut t = 0.0;
        for i in 0..n {
            lap.t_ms.push((t * 1000.0) as u32);
            lap.speed.push((v(i) * 10.0) as u16);
            lap.brake.push(if (460..495).contains(&i) { 80 } else { 0 });
            lap.throttle
                .push(if (460..510).contains(&i) { 0 } else { 100 });
            lap.gear.push(if (480..520).contains(&i) { 2 } else { 5 });
            t += 5.0 / (v(i) / 3.6);
        }
        lap.time_s = t;
        l.lap(&store, "s1", lap, None);
        // Let go, it has written what it was given.
        drop(l);
        let parts = crate::lake::folder(store.dir(), "s1").join("telemetry");
        let names: Vec<String> = std::fs::read_dir(&parts)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names.len(), 1, "{parts:?}");
        assert!(names[0].starts_with("run-"), "sealed: {names:?}");
        let corners = crate::lake::folder(store.dir(), "s1").join("corners");
        assert_eq!(
            std::fs::read_dir(&corners).unwrap().count(),
            1,
            "{corners:?}"
        );
    }
}
