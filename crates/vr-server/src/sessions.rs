//! Past sessions, one JSON file each.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use vr_core::{Poll, SourceError, TelemetrySource};
use vr_engine::{LapTrace, RaceState, SessionRecord, SourceKind};

/// The directory sessions are kept in: `$VR_SESSIONS`, or next to the
/// discovery file.
pub fn sessions_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("VR_SESSIONS").filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    crate::discovery_path()
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default()
        .join("sessions")
}

#[derive(Debug, Clone)]
pub struct SessionStore {
    dir: PathBuf,
}

/// A lap that was recorded.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TraceLine {
    pub lap: i32,
    pub time_s: f64,
    pub pit: bool,
}

impl TraceLine {
    /// From `007_92345ms_pit.json.zst` (or `.json`, written before).
    fn of(name: &str) -> Option<Self> {
        let stem = name
            .strip_suffix(".json.zst")
            .or_else(|| name.strip_suffix(".json"))?;
        let (lap, rest) = stem.split_once('_')?;
        let (ms, rest) = rest.split_once("ms")?;
        Some(Self {
            lap: lap.parse().ok()?,
            time_s: ms.parse::<u64>().ok()? as f64 / 1000.0,
            pit: rest == "_pit",
        })
    }
}

/// A session read from a file, with its laps.
pub type ReadSession = (SessionRecord, Vec<LapTrace>);

/// Why a session could not be found.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FindError {
    #[error("no session matches {0:?}")]
    None(String),
    #[error("{0:?} matches several sessions: {1}")]
    Several(String, String),
}

impl SessionStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The folder the corners read off tracks are kept in
    /// ([`vr_engine::tracks::file_name`]).
    pub fn tracks_dir(&self) -> PathBuf {
        self.dir.join("tracks")
    }

    /// Teaches [`vr_engine::tracks::learn`] the corners kept for a track
    /// with none written, matched by name and length (within
    /// [`vr_engine::tracks::SAME_LENGTH_M`]), so that they are named live
    /// too. Whether any were.
    pub fn learn_corners(&self, track: &str, length_m: f64) -> bool {
        use vr_engine::tracks;
        if tracks::bends(track, length_m).is_some() {
            return false;
        }
        let read = self
            .corners_file(track, length_m)
            .and_then(|f| std::fs::read_to_string(f).ok())
            .map(|text| tracks::from_lines(&text))
            .filter(|r| !r.is_empty());
        read.is_some_and(|r| {
            tracks::learn(track, length_m, &r);
            true
        })
    }

    /// The file the corners of a track are kept in
    /// ([`vr_engine::tracks::file_name`]), matched by name and length
    /// (within [`vr_engine::tracks::SAME_LENGTH_M`]): `None` when none is.
    pub fn corners_file(&self, track: &str, length_m: f64) -> Option<PathBuf> {
        use vr_engine::tracks;
        let want = tracks::slug(track);
        std::fs::read_dir(self.tracks_dir())
            .ok()?
            .flatten()
            .find(|f| {
                let name = f.file_name().to_string_lossy().into_owned();
                tracks::of_file(&name)
                    .is_some_and(|(s, m)| s == want && (m - length_m).abs() < tracks::SAME_LENGTH_M)
            })
            .map(|f| f.path())
    }

    /// Ids come from file names, and go back into them.
    fn stem(&self, id: &str) -> PathBuf {
        let safe: String = id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
            .collect();
        self.dir.join(safe)
    }

    /// The session's file: JSON compressed with zstd.
    fn path(&self, id: &str) -> PathBuf {
        self.stem(id).with_extension("json.zst")
    }

    /// Where a session was kept before files were compressed.
    fn plain(&self, id: &str) -> PathBuf {
        self.stem(id).with_extension("json")
    }

    /// Replaces the file atomically, so a crash cannot leave half of it.
    fn write(&self, r: &SessionRecord) -> anyhow::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let path = self.path(&r.id);
        let tmp = self.stem(&r.id).with_extension("json.zst.tmp");
        std::fs::write(&tmp, pack(&serde_json::to_vec(r)?, SESSION_LEVEL)?)?;
        std::fs::rename(&tmp, &path)?;
        let plain = self.plain(&r.id);
        if plain.exists() {
            std::fs::remove_file(plain)?;
        }
        Ok(())
    }

    fn read(path: &Path) -> Option<SessionRecord> {
        serde_json::from_slice(&unpack(path)?).ok()
    }

    /// Saves a session, joined with what was kept of it before. Returns its
    /// id.
    pub fn save(&self, mut r: SessionRecord) -> anyhow::Result<String> {
        // Only the same day's files: this runs while driving.
        let day: String = r.id.chars().take(8).collect();
        let old = self
            .read_all(&day)
            .into_iter()
            .find(|o| o.id == r.id || r.same_session(o));
        if let Some(old) = old {
            r.merge_older(&old);
        }
        self.write(&r)?;
        Ok(r.id)
    }

    /// What stops cost on the track: of the latest session that shows it,
    /// with the same car if there is one.
    pub fn pit_loss(&self, track: &str, car: &str) -> Option<f64> {
        let mut there: Vec<SessionRecord> = self
            .read_all("")
            .into_iter()
            .filter(|r| r.track.as_deref() == Some(track))
            .collect();
        there.sort_by_key(|r| (r.car.as_deref() == Some(car), r.started_ms));
        there.iter().rev().find_map(vr_engine::pit_loss_of)
    }

    /// The directory of the laps of a session.
    fn trace_dir(&self, id: &str) -> PathBuf {
        self.stem(id).with_extension("laps")
    }

    /// Keeps a lap; one recorded before under the same number goes.
    pub fn save_trace(&self, id: &str, t: &LapTrace) -> anyhow::Result<()> {
        let dir = self.trace_dir(id);
        std::fs::create_dir_all(&dir)?;
        for (old, path) in self.trace_files(id) {
            if old.lap == t.lap {
                std::fs::remove_file(path)?;
            }
        }
        // The list is made from the names alone.
        let name = format!(
            "{:03}_{}ms{}.json.zst",
            t.lap,
            (t.time_s * 1000.0).round() as u64,
            if t.pit { "_pit" } else { "" }
        );
        std::fs::write(dir.join(name), pack(&serde_json::to_vec(t)?, TRACE_LEVEL)?)?;
        Ok(())
    }

    fn trace_files(&self, id: &str) -> Vec<(TraceLine, PathBuf)> {
        let Ok(dir) = std::fs::read_dir(self.trace_dir(id)) else {
            return Vec::new();
        };
        let mut all: Vec<_> = dir
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                Some((TraceLine::of(&name)?, e.path()))
            })
            .collect();
        all.sort_by_key(|(t, _)| t.lap);
        all
    }

    /// The laps of a session that were recorded.
    pub fn traces(&self, id: &str) -> Vec<TraceLine> {
        self.trace_files(id).into_iter().map(|(t, _)| t).collect()
    }

    pub fn trace(&self, id: &str, lap: i32) -> Option<LapTrace> {
        let (_, path) = self
            .trace_files(id)
            .into_iter()
            .find(|(t, _)| t.lap == lap)?;
        serde_json::from_slice(&unpack(&path)?).ok()
    }

    /// All sessions, newest first. Files that cannot be read are left out.
    pub fn list(&self) -> Vec<SessionRecord> {
        let mut all = self.read_all("");
        all.sort_by(|a, b| b.started_ms.cmp(&a.started_ms).then(b.id.cmp(&a.id)));
        all
    }

    /// Sessions whose file name starts with `prefix`.
    fn read_all(&self, prefix: &str) -> Vec<SessionRecord> {
        let Ok(dir) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        dir.flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(prefix))
            .map(|e| e.path())
            .filter(|p| is_session_file(p))
            .filter_map(|p| Self::read(&p))
            .collect()
    }

    /// By id, the beginning of one, `last`, or a number (1 is the newest).
    pub fn find(&self, key: &str) -> Result<SessionRecord, FindError> {
        let all = self.list();
        if key == "last" {
            return all.into_iter().next().ok_or(FindError::None(key.into()));
        }
        // An id starts with a date: eight digits are never a position.
        if key.len() < 8
            && let Ok(n) = key.parse::<usize>()
        {
            return n
                .checked_sub(1)
                .and_then(|i| all.into_iter().nth(i))
                .ok_or(FindError::None(key.into()));
        }
        if let Some(exact) = all.iter().find(|r| r.id == key) {
            return Ok(exact.clone());
        }
        let mut hits: Vec<SessionRecord> =
            all.into_iter().filter(|r| r.id.starts_with(key)).collect();
        match hits.len() {
            0 => Err(FindError::None(key.into())),
            1 => Ok(hits.remove(0)),
            _ => {
                let ids: Vec<&str> = hits.iter().map(|r| r.id.as_str()).collect();
                Err(FindError::Several(key.into(), ids.join(", ")))
            }
        }
    }

    /// Sets the note (empty removes it).
    pub fn note(&self, key: &str, note: &str) -> anyhow::Result<SessionRecord> {
        let mut r = self.find(key)?;
        r.note = Some(note.trim().to_string()).filter(|n| !n.is_empty());
        self.write(&r)?;
        Ok(r)
    }

    /// Adds and removes tags. A tag is kept lower case, without spaces at
    /// its ends; the tags sorted, each once.
    pub fn tag(&self, key: &str, add: &[&str], remove: &[&str]) -> anyhow::Result<SessionRecord> {
        let mut r = self.find(key)?;
        let clean = |t: &&str| t.trim().to_lowercase();
        let gone: Vec<String> = remove.iter().map(clean).collect();
        r.tags.retain(|t| !gone.contains(t));
        r.tags
            .extend(add.iter().map(clean).filter(|t| !t.is_empty()));
        r.tags.sort();
        r.tags.dedup();
        self.write(&r)?;
        Ok(r)
    }

    /// The session and everything kept of it: its laps and its lake.
    pub fn delete(&self, key: &str) -> anyhow::Result<SessionRecord> {
        let r = self.find(key)?;
        for file in [self.path(&r.id), self.plain(&r.id)] {
            if file.exists() {
                std::fs::remove_file(file)?;
            }
        }
        for dir in [self.trace_dir(&r.id), crate::lake::folder(&self.dir, &r.id)] {
            if dir.is_dir() {
                std::fs::remove_dir_all(dir)?;
            }
        }
        Ok(r)
    }

    /// Sessions and laps kept as plain JSON before, compressed. The files
    /// rewritten.
    pub fn compress(&self) -> anyhow::Result<usize> {
        let mut done = 0;
        for r in self.read_all("") {
            if self.plain(&r.id).exists() {
                self.write(&r)?;
                done += 1;
            }
            for (_, path) in self.trace_files(&r.id) {
                if path.extension().is_some_and(|e| e == "json")
                    && let Some(t) = std::fs::read(&path)
                        .ok()
                        .and_then(|b| serde_json::from_slice::<LapTrace>(&b).ok())
                {
                    self.save_trace(&r.id, &t)?;
                    done += 1;
                }
            }
        }
        Ok(done)
    }
}

/// zstd levels, from the sizes measured in `docs/storage.md`: a session file
/// is rewritten every half minute, a lap once.
const SESSION_LEVEL: i32 = 19;
const TRACE_LEVEL: i32 = 9;

fn pack(bytes: &[u8], level: i32) -> std::io::Result<Vec<u8>> {
    zstd::encode_all(bytes, level)
}

/// A file's bytes, uncompressed when its name ends in `.zst`.
fn unpack(path: &Path) -> Option<Vec<u8>> {
    let bytes = std::fs::read(path).ok()?;
    if path.extension().is_some_and(|e| e == "zst") {
        zstd::decode_all(bytes.as_slice()).ok()
    } else {
        Some(bytes)
    }
}

/// `<id>.json.zst`, or `<id>.json` kept before.
pub fn is_session_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.ends_with(".json") || n.ends_with(".json.zst"))
}

/// Reads a finite source (a recorded file) to its end and keeps its
/// sessions with their lap traces and every frame in their lake, as
/// `vr serve` keeps a session driven. Returns the kept ids.
pub fn import_from(
    store: &SessionStore,
    source: &mut dyn TelemetrySource,
) -> anyhow::Result<Vec<String>> {
    let mut state = RaceState::new(source.game(), SourceKind::Replay, source.capabilities());
    let mut lake = crate::lake::Writer::new()?;
    let mut ids = Vec::new();
    let mut keep = |(r, laps): ReadSession, lake: &mut crate::lake::Writer| {
        let id = store.save(r)?;
        for lap in &laps {
            store.save_trace(&id, lap)?;
        }
        lake.flush(store.dir(), &id)?;
        lake.seal(store.dir(), &id)?;
        ids.push(id);
        anyhow::Ok(())
    };
    drive(
        source,
        &mut state,
        &mut lake,
        |lake, f| lake.push(f),
        |lake, t, e| lake.channels(t, &e.channels),
        |lake, done| keep(done, lake),
    )?;
    Ok(ids)
}

/// The sessions kept from a log, and what of it was read.
#[derive(Debug, Clone, PartialEq)]
pub struct Imported {
    pub ids: Vec<String>,
    /// How many of its channels were read.
    pub read: usize,
    /// The names of those it holds that were not.
    pub unread: Vec<String>,
}

/// Keeps the sessions of a MoTeC log (`.ld`, with the lap beacons of the
/// `.ldx` beside it), read `hz` times a second.
pub fn import_motec(store: &SessionStore, path: &Path, hz: f64) -> anyhow::Result<Imported> {
    let mut source = vr_replay::MotecSource::open(path, hz)?;
    let (read, unread) = (source.read, std::mem::take(&mut source.unread));
    Ok(Imported {
        ids: import_from(store, &mut source)?,
        read,
        unread,
    })
}

/// Runs a finite source to its end and returns the sessions in it.
pub fn read_sessions(
    source: &mut dyn TelemetrySource,
    state: &mut RaceState,
) -> Result<Vec<ReadSession>, SourceError> {
    let mut out = Vec::new();
    drive(
        source,
        state,
        &mut out,
        |_, _| {},
        |_, _, _| {},
        |out, done| {
            out.push(done);
            Ok(())
        },
    )
    .map_err(|e| match e.downcast::<SourceError>() {
        Ok(e) => e,
        Err(e) => SourceError::Format(format!("{e:#}")),
    })?;
    Ok(out)
}

/// Runs a finite source to its end: each frame and the extras read once
/// a minute are shown to `frame` and `extras`, each session ended, with
/// its lap traces, to `ended`.
fn drive<W>(
    source: &mut dyn TelemetrySource,
    state: &mut RaceState,
    with: &mut W,
    frame: impl Fn(&mut W, &vr_core::Frame),
    extras: impl Fn(&mut W, f64, &vr_core::Extras),
    mut ended: impl FnMut(&mut W, ReadSession) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let mut laps = Vec::new();
    let mut extras_at: Option<f64> = None;
    loop {
        match source.poll(std::time::Duration::ZERO)? {
            Poll::Frame(f) => {
                let t = f.session.time_s;
                frame(with, &f);
                state.ingest(*f);
                for r in state.take_finished() {
                    ended(with, (r, std::mem::take(&mut laps)))?;
                }
                laps.extend(state.take_traces());
                // Once a minute is enough for what changes rarely.
                if extras_at.is_none_or(|e| !(0.0..60.0).contains(&(t - e))) {
                    extras_at = Some(t);
                    if let Some(e) = source.extras() {
                        extras(with, t, &e);
                        state.set_extras(e);
                    }
                }
            }
            Poll::Idle => {}
            Poll::Disconnected => break,
        }
    }
    if let Some(r) = SessionRecord::of(state) {
        ended(with, (r, laps))?;
    }
    Ok(())
}
