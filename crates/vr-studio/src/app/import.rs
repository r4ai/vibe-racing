//! Logs dropped on the window: MoTeC's .ld read here through vr-server,
//! iRacing's .ibt through `vr sessions import`, and what was taken said.

use super::*;

/// Where a file brought to the window is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dropping {
    /// Held over it: let go, it is taken in.
    Over,
    /// Let go, and being read.
    Taking,
}

/// A file brought over the window, let go or taken away.
pub(super) fn dropped((_, event): (iced::window::Id, iced::window::Event)) -> Option<Message> {
    match event {
        iced::window::Event::FileHovered(_) => Some(Message::Hover(true)),
        iced::window::Event::FilesHoveredLeft => Some(Message::Hover(false)),
        iced::window::Event::FileDropped(path) => Some(Message::Import(path)),
        _ => None,
    }
}

/// The log a dropped file belongs to: the `.ld` of a MoTeC `.ldx`.
pub(super) fn log_of(path: std::path::PathBuf) -> std::path::PathBuf {
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("ldx"))
    {
        path.with_extension("ld")
    } else {
        path
    }
}

/// Keeps the sessions of a recorded file: a MoTeC log (with the .ldx
/// beside it) read here, an iRacing .ibt by `vr sessions import` (the
/// studio reads no game's files itself).
pub fn import(store: &SessionStore, path: &std::path::Path) -> Result<Taken, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase());
    let (ids, unread) = match ext.as_deref() {
        Some("ld") => {
            let done = vr_server::import_motec(store, path, IMPORT_HZ)
                .map_err(|e| format!("{name}: {e}"))?;
            (done.ids, Some((done.read, done.unread)))
        }
        Some("ibt") => (import_ibt(store, path, &vr_program())?, None),
        _ => {
            return Err(format!(
                "{name}: 取り込めるのは MoTeC の .ld と iRacing の .ibt です"
            ));
        }
    };
    let laps: usize = ids
        .iter()
        .filter_map(|id| store.find(id).ok())
        .map(|r| r.laps_completed)
        .sum();
    Ok(Taken {
        said: taken_said(&name, ids.len(), laps, unread),
        ids,
    })
}

/// The sessions kept from a dropped file, and what to say of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Taken {
    pub ids: Vec<String>,
    pub said: String,
}

/// Names of channels not read said at most, the rest counted.
pub(super) const UNREAD_SAID: usize = 6;

/// What came in from `name`: sessions and laps, and of a log the
/// channels read and those left, so the mapping can be checked.
pub(super) fn taken_said(
    name: &str,
    sessions: usize,
    laps: usize,
    unread: Option<(usize, Vec<String>)>,
) -> String {
    let mut s = if sessions == 0 {
        format!("{name}: 取り込める周がありません")
    } else {
        format!("{name}: {sessions} セッション・{laps} 周")
    };
    if let Some((read, left)) = unread {
        s += &format!("。読んだチャンネル {read}");
        if !left.is_empty() {
            let more = left.len().saturating_sub(UNREAD_SAID);
            s += &format!(
                "、使っていないもの {}: {}{}",
                left.len(),
                left[..left.len().min(UNREAD_SAID)].join(", "),
                if more > 0 {
                    format!(" ほか {more}")
                } else {
                    String::new()
                }
            );
        }
    }
    s
}

/// The `vr` beside this program, else the one on the path.
pub(super) fn vr_program() -> std::path::PathBuf {
    std::env::current_exe()
        .ok()
        .map(|e| e.with_file_name(format!("vr{}", std::env::consts::EXE_SUFFIX)))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| std::path::PathBuf::from("vr"))
}

/// `vr sessions import <path>` into `store`: the ids it printed, or what
/// it said went wrong.
pub(super) fn import_ibt(
    store: &SessionStore,
    path: &std::path::Path,
    vr: &std::path::Path,
) -> Result<Vec<String>, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let out = std::process::Command::new(vr)
        .env("VR_SESSIONS", store.dir())
        .env("VR_LOG", "warn")
        .args(["sessions", "import"])
        .arg(path)
        .output()
        .map_err(|e| format!("{name}: vr を起動できません（{e}）"))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        return Err(format!("{name}: {}", why.trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect())
}

/// Samples a second read from an imported log, as `vr sessions import`.
pub(super) const IMPORT_HZ: f64 = 60.0;

impl App {
    /// Starts taking in a dropped log, once even if dropped twice.
    pub(super) fn take(&mut self, path: std::path::PathBuf) -> Task<Message> {
        // A log and its beacons dropped together are one file.
        let path = log_of(path);
        if self.taking.contains(&path) {
            return Task::none();
        }
        if self.taking.is_empty() {
            self.error = None;
            self.notice = None;
        }
        self.taking.push(path.clone());
        self.drop = Some(Dropping::Taking);
        let store = self.store.clone();
        let from = path.clone();
        Task::perform(blocking(move || import(&store, &from)), move |r| {
            Message::Imported(path.clone(), r)
        })
    }

    /// A log taken in, or why not; when the last is in, the first run opens.
    pub(super) fn taken_in(
        &mut self,
        path: std::path::PathBuf,
        done: Result<Taken, String>,
    ) -> Task<Message> {
        self.taking.retain(|p| *p != path);
        match done {
            Ok(t) => {
                self.taken.extend(t.ids);
                self.notice = Some(match self.notice.take() {
                    Some(n) => format!("{n}\n{}", t.said),
                    None => t.said,
                });
            }
            Err(e) => self.error = Some(e),
        }
        if !self.taking.is_empty() {
            return Task::none();
        }
        self.drop = None;
        let open = std::mem::take(&mut self.taken)
            .into_iter()
            .next()
            .map(Message::Open);
        Task::batch([
            self.refresh(),
            open.map_or(Task::none(), |m| self.update(m)),
        ])
    }
}

/// The logger a session was read from, where it is not a game's own feed.
pub(super) fn read_from(game: &str) -> Option<&'static str> {
    (game == "motec").then_some("MoTeC")
}
