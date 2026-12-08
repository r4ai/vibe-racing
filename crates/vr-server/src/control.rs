//! What the agent may tell the game, and telling it. Capabilities are set
//! before the race (`control.json`): each command is done at once (`auto`),
//! done only when the call says the driver agreed (`ask`), or never (`deny`),
//! within limits. Everything done or refused is an event.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use vr_core::{Command, ControlError, Controller, SetupPlace};

/// How a capability is granted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Done when asked.
    Auto,
    /// Done when the call says the driver agreed (`confirmed`).
    #[default]
    Ask,
    /// Never done.
    Deny,
}

/// One capability: how it is granted and within what.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Grant {
    pub mode: Mode,
    /// Values outside are refused (litres, kPa, the setting's own scale).
    pub min: Option<f64>,
    pub max: Option<f64>,
}

/// A grant written as just its mode: `"pit.fuel": "auto"`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
enum GrantText {
    Mode(Mode),
    Full(Grant),
}

impl From<GrantText> for Grant {
    fn from(g: GrantText) -> Self {
        match g {
            GrantText::Mode(mode) => Grant {
                mode,
                ..Default::default()
            },
            GrantText::Full(g) => g,
        }
    }
}

/// A key the game reads, for settings its SDK cannot change: a name such as
/// `F5`, `Ctrl+Shift+B`, `[`, `Num+`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Binding {
    pub up: String,
    pub down: String,
}

/// The capabilities, as written in `control.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Policy {
    /// For capabilities not named. `ask` unless set.
    pub default: Mode,
    /// `pit.fuel`, `pit.tyres`, `pit.repair`, `pit.tearoff`, `pit.clear`,
    /// `chat`, `record`, `setup.install`, `adjust.<id>`, or `adjust.*` for
    /// every setting.
    #[serde(deserialize_with = "grants")]
    pub grants: BTreeMap<String, Grant>,
    /// Commands a minute at the most, whatever they are.
    pub per_minute: u32,
    /// Keys for in-car settings by id: `"brake_bias": {"up": "F6", "down": "F5"}`.
    pub keys: BTreeMap<String, Binding>,
    /// Everything is `auto` (within its limits): for a race with nobody to ask.
    pub bypass: bool,
}

/// The grants written, over the defaults: a file names only what it changes.
fn grants<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeMap<String, Grant>, D::Error> {
    let raw: BTreeMap<String, GrantText> = BTreeMap::deserialize(d)?;
    let mut all = default_grants();
    all.extend(raw.into_iter().map(|(k, v)| (k, v.into())));
    Ok(all)
}

/// Without `control.json`: the pit crew's list, the in-car settings, the
/// recording and new setup files (never over one) are done at once (there
/// is no time to ask in a race); what others read (chat) waits for the
/// driver's yes.
fn default_grants() -> BTreeMap<String, Grant> {
    let auto = |cap: &str| {
        (
            cap.to_string(),
            Grant {
                mode: Mode::Auto,
                ..Default::default()
            },
        )
    };
    [
        auto("pit.*"),
        auto("adjust.*"),
        auto("record"),
        auto("setup.*"),
        ("chat".to_string(), Grant::default()),
    ]
    .into_iter()
    .collect()
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            default: Mode::Ask,
            grants: default_grants(),
            per_minute: 30,
            keys: BTreeMap::new(),
            bypass: false,
        }
    }
}

/// Why a command was not given.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum Refusal {
    #[error("`{0}` is denied in control.json")]
    Denied(String),
    #[error("`{0}` needs the driver's yes: ask, then call again with `--yes` (`confirmed`)")]
    NeedsYes(String),
    #[error("`{cap}`: {value} is outside {min:?}..{max:?} allowed in control.json")]
    OutOfRange {
        cap: String,
        value: f64,
        min: Option<f64>,
        max: Option<f64>,
    },
    #[error("too many commands: {0} a minute at the most")]
    TooMany(u32),
}

impl Policy {
    /// Reads `control.json`; none there is the default (everything asks).
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(s) => Ok(serde_json::from_str(&s)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    /// The grant of a capability: its own, else `adjust.*` / `pit.*`, else
    /// the default.
    pub fn grant(&self, cap: &str) -> Grant {
        let family = cap.split_once('.').map(|(f, _)| format!("{f}.*"));
        let g = self
            .grants
            .get(cap)
            .or_else(|| family.as_ref().and_then(|f| self.grants.get(f)))
            .cloned()
            .unwrap_or(Grant {
                mode: self.default,
                ..Default::default()
            });
        if self.bypass && g.mode != Mode::Deny {
            return Grant {
                mode: Mode::Auto,
                ..g
            };
        }
        g
    }

    /// Whether a command may be given now.
    pub fn allows(&self, cmd: &Command, confirmed: bool) -> Result<(), Refusal> {
        let cap = cmd.capability();
        let g = self.grant(&cap);
        match g.mode {
            Mode::Deny => return Err(Refusal::Denied(cap)),
            Mode::Ask if !confirmed => return Err(Refusal::NeedsYes(cap)),
            _ => {}
        }
        if let Some(v) = value_of(cmd)
            && (g.min.is_some_and(|m| v < m) || g.max.is_some_and(|m| v > m))
        {
            return Err(Refusal::OutOfRange {
                cap,
                value: v,
                min: g.min,
                max: g.max,
            });
        }
        Ok(())
    }
}

/// The number a limit applies to.
fn value_of(cmd: &Command) -> Option<f64> {
    match cmd {
        Command::PitFuel { litres } => *litres,
        Command::PitTyres { kpa, .. } => *kpa,
        Command::Adjust { value, .. } => Some(*value),
        _ => None,
    }
}

/// Where the commands of the last minute are kept, so the limit holds
/// across one-shot `vr control` calls and the server alike: next to the
/// capabilities file.
pub fn history_path(policy: &Path) -> PathBuf {
    policy.with_file_name("control-history.json")
}

/// Where every command given or refused is written down, one JSON line
/// each, whichever process gave it.
pub fn log_path(policy: &Path) -> PathBuf {
    policy.with_file_name("control-log.jsonl")
}

/// Where the capabilities are written: `VR_CONTROL`, else next to the
/// discovery file.
pub fn policy_path() -> PathBuf {
    policy_path_from(std::env::var_os("VR_CONTROL"))
}

/// [`policy_path`] with `VR_CONTROL` as given (unset or empty: the default).
fn policy_path_from(var: Option<std::ffi::OsString>) -> PathBuf {
    var.filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            crate::discovery_path()
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_default()
                .join("control.json")
        })
}

/// Why a request was not done.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ControlFailure {
    /// The policy says no.
    #[error("{0}")]
    Refused(#[from] Refusal),
    /// The game (or this computer) cannot do it.
    #[error("{0}")]
    Unable(String),
}

/// Presses keys in the game window.
pub trait Keys: Send {
    fn press(&mut self, key: &str) -> Result<(), ControlError>;
}

/// A request to the game.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ControlRequest {
    #[serde(flatten)]
    pub command: Command,
    /// The driver said yes (for capabilities that ask).
    #[serde(default)]
    pub confirmed: bool,
    /// Say what would be done, do nothing.
    #[serde(default)]
    pub dry_run: bool,
}

/// What came of a request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ControlReport {
    pub capability: String,
    pub done: bool,
    pub detail: String,
    /// For a setting: its value before and after, from the telemetry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<f64>,
}

impl ControlReport {
    fn said(capability: String, detail: String) -> Self {
        Self {
            capability,
            done: false,
            detail,
            from: None,
            to: None,
        }
    }
}

/// The setups of the car being driven.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetupList {
    pub game: String,
    /// The car's setup folder.
    pub dir: String,
    /// The setup the car has now, as the game names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loaded: Option<String>,
    pub files: Vec<SetupFile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetupFile {
    /// Path under the car's folder, with `/` between folders.
    pub name: String,
    pub bytes: u64,
    /// Last changed, ms since the Unix epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified_ms: Option<i64>,
}

/// Folders below the car's that are looked in.
const SETUP_DEPTH: usize = 3;

fn list(root: &Path, dir: &Path, ext: &str, depth: usize, out: &mut Vec<SetupFile>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let path = e.path();
        let Ok(meta) = e.metadata() else { continue };
        if meta.is_dir() {
            if depth < SETUP_DEPTH {
                list(root, &path, ext, depth + 1, out);
            }
        } else if has_extension(&path, ext) {
            let rel = path.strip_prefix(root).unwrap_or(&path);
            out.push(SetupFile {
                name: rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/"),
                bytes: meta.len(),
                modified_ms: meta
                    .modified()
                    .ok()
                    .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as i64),
            });
        }
    }
}

fn has_extension(path: &Path, ext: &str) -> bool {
    path.extension()
        .is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case(ext))
}

/// Where a setup goes: `name` (the source's file name by default) under the
/// car's folder, never outside it, with the game's extension.
fn target(place: &SetupPlace, from: &str, name: Option<&str>) -> Result<PathBuf, String> {
    let name = name.unwrap_or_else(|| vr_core::file_name(from));
    let rel = Path::new(name);
    let plain = rel
        .components()
        .all(|c| matches!(c, std::path::Component::Normal(_)));
    if name.is_empty() || !plain || name.contains('\\') {
        return Err(format!(
            "`{name}`: a name under the car's folder (`sprint.{0}`, `vr/sprint.{0}`)",
            place.extension
        ));
    }
    if !has_extension(rel, &place.extension) {
        return Err(format!("`{name}`: setups are .{} files", place.extension));
    }
    // Part by part, so the path has this computer's separators.
    let mut to = place.dir.clone();
    to.extend(rel.components());
    Ok(to)
}

/// Copies `from` to `to`, which must not be there yet.
fn copy_new(from: &Path, to: &Path) -> Result<(), String> {
    if !from.is_file() {
        return Err(format!("no file {}", from.display()));
    }
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(to)
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => format!(
                "{} is there already: give another name (setups are never overwritten)",
                to.display()
            ),
            _ => format!("{}: {e}", to.display()),
        })?;
    let mut src = std::fs::File::open(from).map_err(|e| format!("{}: {e}", from.display()))?;
    std::io::copy(&mut src, &mut out).map_err(|e| format!("{}: {e}", to.display()))?;
    Ok(())
}

/// Everything the game can be told, under the policy.
pub struct Control {
    pub policy: Policy,
    controller: Option<Box<dyn Controller>>,
    keys: Option<Box<dyn Keys>>,
    /// When the commands of the last minute were given, ms since the epoch.
    sent: Vec<i64>,
    /// Where `sent` is kept between processes (none: only in memory).
    history: Option<PathBuf>,
    /// Where outcomes are written down (`log_path`; none: not written).
    log: Option<PathBuf>,
}

const MINUTE_MS: i64 = 60_000;

/// A lock between processes: a file that only one can create. Without it
/// (none can be made) the history is used unlocked.
struct Lock(Option<PathBuf>);

impl Lock {
    /// Waiting for another process at the most.
    const WAIT: Duration = Duration::from_secs(2);
    /// A lock older than this was left by a process that died.
    const STALE: Duration = Duration::from_secs(10);

    fn take(of: &Path) -> Self {
        let path = of.with_extension("lock");
        let until = std::time::Instant::now() + Self::WAIT;
        loop {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(_) => return Self(Some(path)),
                Err(e) if Self::held(e.kind()) => {
                    let stale = std::fs::metadata(&path)
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|m| m.elapsed().ok())
                        .is_some_and(|age| age > Self::STALE);
                    if stale {
                        let _ = std::fs::remove_file(&path);
                    } else if std::time::Instant::now() > until {
                        return Self(None);
                    } else {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                }
                Err(_) => return Self(None),
            }
        }
    }
}

impl Lock {
    /// Whether creating the lock failed because another process has it: on
    /// Windows a lock being deleted refuses with "access denied", not
    /// "exists", and must be waited for as well.
    fn held(kind: std::io::ErrorKind) -> bool {
        matches!(
            kind,
            std::io::ErrorKind::AlreadyExists | std::io::ErrorKind::PermissionDenied
        )
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        if let Some(p) = &self.0 {
            let _ = std::fs::remove_file(p);
        }
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

/// Presses at the most for one setting change.
const MAX_PRESSES: usize = 40;
/// Time for the game to show a press in its telemetry.
const SETTLE: Duration = Duration::from_millis(120);

impl Control {
    pub fn new(
        policy: Policy,
        controller: Option<Box<dyn Controller>>,
        keys: Option<Box<dyn Keys>>,
    ) -> Self {
        Self {
            policy,
            controller,
            keys,
            sent: Vec::new(),
            history: None,
            log: None,
        }
    }

    /// Writes every outcome (done or not; dry runs aside) to `path`.
    pub fn logged(mut self, path: PathBuf) -> Self {
        self.log = Some(path);
        self
    }

    fn write_down(&self, req: &ControlRequest, result: &Result<ControlReport, ControlFailure>) {
        let Some(path) = &self.log else { return };
        let (done, detail) = match result {
            Ok(r) => (r.done, r.detail.clone()),
            Err(e) => (false, e.to_string()),
        };
        let line = serde_json::json!({
            "at_ms": now_ms(),
            "capability": req.command.capability(),
            "command": req.command,
            "done": done,
            "detail": detail,
        });
        // A log that cannot be written does not stop the car being told.
        let _ = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .and_then(|mut f| {
                use std::io::Write;
                writeln!(f, "{line}")
            });
    }

    /// Counts the commands of every process that keeps its history in
    /// `path` (`history_path`), not just this one's.
    pub fn shared(mut self, path: PathBuf) -> Self {
        self.history = Some(path);
        self
    }

    fn throttle(&mut self) -> Result<(), Refusal> {
        self.throttle_at(now_ms())
    }

    fn throttle_at(&mut self, now: i64) -> Result<(), Refusal> {
        let Some(path) = self.history.clone() else {
            return self.count(now);
        };
        // Read, check and write under one lock: other processes may be
        // giving commands at the same moment.
        let _lock = Lock::take(&path);
        self.sent = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        self.count(now)?;
        if let Ok(json) = serde_json::to_vec(&self.sent) {
            // Best effort: a limit that cannot be shared still holds here.
            let _ = std::fs::write(&path, json);
        }
        Ok(())
    }

    /// Counts a command against the last minute's.
    fn count(&mut self, now: i64) -> Result<(), Refusal> {
        self.sent.retain(|t| (0..MINUTE_MS).contains(&(now - t)));
        if self.sent.len() >= self.policy.per_minute as usize {
            return Err(Refusal::TooMany(self.policy.per_minute));
        }
        self.sent.push(now);
        Ok(())
    }

    /// Gives a command. `value_now` reads an in-car setting from the latest
    /// telemetry (for settings changed with keys); `info` is the game's own
    /// description of the session (for where the car's setups are).
    pub fn run(
        &mut self,
        req: &ControlRequest,
        value_now: &dyn Fn(&str) -> Option<f64>,
        info: Option<&serde_json::Value>,
    ) -> Result<ControlReport, ControlFailure> {
        let result = self.run_unwritten(req, value_now, info);
        if !req.dry_run {
            self.write_down(req, &result);
        }
        result
    }

    fn run_unwritten(
        &mut self,
        req: &ControlRequest,
        value_now: &dyn Fn(&str) -> Option<f64>,
        info: Option<&serde_json::Value>,
    ) -> Result<ControlReport, ControlFailure> {
        let cmd = &req.command;
        let cap = cmd.capability();
        self.policy.allows(cmd, req.confirmed)?;
        // The limits hold for what the game is really sent, once rounded.
        if let Some(c) = self.controller.as_ref().filter(|c| c.supports(cmd)) {
            let sent = c.as_sent(cmd);
            if sent != *cmd {
                self.policy.allows(&sent, true)?;
            }
        }
        let unable = ControlFailure::Unable;
        if let Command::SetupInstall { from, name } = cmd {
            let place = self.setup_place(info).map_err(unable)?;
            let to = target(&place, from, name.as_deref()).map_err(unable)?;
            if req.dry_run {
                return Ok(ControlReport::said(
                    cap,
                    format!("would: {}", cmd.describe()),
                ));
            }
            self.throttle()?;
            copy_new(Path::new(from), &to).map_err(unable)?;
            return Ok(ControlReport {
                done: true,
                ..ControlReport::said(cap, format!("setup put in {}", to.display()))
            });
        }
        let by_game = self.controller.as_ref().is_some_and(|c| c.supports(cmd));
        let by_keys = matches!(cmd, Command::Adjust { id, .. } if self.keys.is_some() && self.policy.keys.contains_key(id));
        if !by_game && !by_keys {
            let why = match cmd {
                Command::Adjust { id, .. } => format!(
                    "no key binding for `{id}`: add \"keys\": {{\"{id}\": {{\"up\": \"..\", \"down\": \"..\"}}}} to control.json"
                ),
                _ => format!(
                    "{} cannot do `{cap}`",
                    self.controller.as_ref().map_or("this game", |c| c.game())
                ),
            };
            return Err(unable(why));
        }
        if req.dry_run {
            return Ok(ControlReport {
                capability: cap,
                done: false,
                detail: format!("would: {}", cmd.describe()),
                from: None,
                to: None,
            });
        }
        self.throttle()?;
        if by_game {
            let c = self
                .controller
                .as_mut()
                .ok_or_else(|| unable("no controller".into()))?;
            let out = c.send(cmd).map_err(|e| unable(e.to_string()))?;
            return Ok(ControlReport {
                capability: cap,
                done: out.sent,
                detail: out.detail,
                from: None,
                to: None,
            });
        }
        let Command::Adjust { id, value } = cmd else {
            unreachable!("only settings go by keys")
        };
        let binding = self.policy.keys[id].clone();
        let grant = self.policy.grant(&cap);
        let range = (
            grant.min.unwrap_or(f64::NEG_INFINITY),
            grant.max.unwrap_or(f64::INFINITY),
        );
        let keys = self.keys.as_mut().ok_or_else(|| unable("no keys".into()))?;
        adjust(
            keys.as_mut(),
            &binding,
            id,
            *value,
            range,
            value_now,
            SETTLE,
        )
        .map(|(from, to)| ControlReport {
            capability: cap,
            done: true,
            detail: format!("{id} {from} -> {to}"),
            from: Some(from),
            to: Some(to),
        })
        .map_err(unable)
    }

    fn setup_place(&self, info: Option<&serde_json::Value>) -> Result<SetupPlace, String> {
        let c = self
            .controller
            .as_ref()
            .ok_or("no game that takes commands")?;
        c.setup_place(info).ok_or_else(|| {
            format!(
                "{}: no setup folder (it keeps none, or the car is not known yet)",
                c.game()
            )
        })
    }

    /// The setups of the car being driven, as files.
    pub fn setups(&self, info: Option<&serde_json::Value>) -> Result<SetupList, String> {
        let place = self.setup_place(info)?;
        let mut files = Vec::new();
        list(&place.dir, &place.dir, &place.extension, 0, &mut files);
        files.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(SetupList {
            game: self.game().unwrap_or_default().to_string(),
            dir: place.dir.display().to_string(),
            loaded: place.loaded,
            files,
        })
    }

    /// The game commands go to.
    pub fn game(&self) -> Option<&str> {
        self.controller.as_ref().map(|c| c.game())
    }

    /// What may be done and what the game can do.
    pub fn status(&self) -> ControlStatus {
        let examples = [
            Command::PitFuel { litres: None },
            Command::PitTyres {
                corners: vec![vr_core::Corner::Lf],
                kpa: None,
            },
            Command::PitFastRepair { on: true },
            Command::PitTearoff { on: true },
            Command::PitClear,
            Command::Chat {
                text: String::new(),
            },
            Command::ChatMacro { number: 1 },
            Command::Record { on: true },
        ];
        let mut can: Vec<String> = examples
            .iter()
            .filter(|c| self.controller.as_ref().is_some_and(|g| g.supports(c)))
            .map(Command::capability)
            .collect();
        can.dedup();
        if self.controller.as_ref().is_some_and(|c| c.keeps_setups()) {
            can.push("setup.install".into());
        }
        if self.keys.is_some() {
            can.extend(self.policy.keys.keys().map(|id| format!("adjust.{id}")));
        }
        ControlStatus {
            game: self.controller.as_ref().map(|c| c.game().to_string()),
            can,
            policy: self.policy.clone(),
        }
    }
}

/// What may be done and what the game can do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ControlStatus {
    /// The game commands go to (none: it takes none).
    pub game: Option<String>,
    /// The capabilities the game (and the key bindings) can do.
    pub can: Vec<String>,
    pub policy: Policy,
}

impl Default for Control {
    /// No game to tell, under the default policy.
    fn default() -> Self {
        Self::new(Policy::default(), None, None)
    }
}

/// Presses up or down until the setting reads `target` (or the nearest it
/// steps to within the granted `range`), watching the telemetry after each
/// press. A setting left outside `range` is an error, not done.
pub fn adjust(
    keys: &mut dyn Keys,
    binding: &Binding,
    id: &str,
    target: f64,
    (lo, hi): (f64, f64),
    value_now: &dyn Fn(&str) -> Option<f64>,
    settle: Duration,
) -> Result<(f64, f64), String> {
    let from = value_now(id).ok_or_else(|| format!("the game does not show `{id}`"))?;
    let inside = |v: f64| v >= lo - 1e-9 && v <= hi + 1e-9;
    let mut now = from;
    let mut there = false;
    for _ in 0..MAX_PRESSES {
        if (target - now).abs() < 1e-6 {
            there = true;
            break;
        }
        let key = if target > now {
            &binding.up
        } else {
            &binding.down
        };
        keys.press(key).map_err(|e| e.to_string())?;
        std::thread::sleep(settle);
        let next = value_now(id).ok_or_else(|| format!("the game stopped showing `{id}`"))?;
        if (next - now).abs() < 1e-9 {
            return Err(format!(
                "`{id}` did not move on `{key}`: check the binding in control.json"
            ));
        }
        // Away from the target: the keys are the other way round.
        if (next - now).signum() != (target - now).signum() {
            return Err(format!(
                "`{id}` moved away from {target} on `{key}` ({now} -> {next}): are up and down swapped in control.json?"
            ));
        }
        // Past the target (each press goes towards it, so only crossing it
        // can take it farther): the step is coarser than asked; keep the
        // nearer (the one there when both are as near), but never one
        // outside the range granted when the other is inside.
        let gap = (target - next).abs();
        if (target - now).signum() != (target - next).signum() {
            let back = if target > next {
                &binding.up
            } else {
                &binding.down
            };
            let go_back = if inside(now) == inside(next) {
                (target - now).abs() < gap
            } else {
                inside(now)
            };
            if go_back {
                keys.press(back).map_err(|e| e.to_string())?;
                std::thread::sleep(settle);
                now = value_now(id).unwrap_or(now);
            } else {
                now = next;
            }
            there = true;
            break;
        }
        now = next;
    }
    if !there && (target - now).abs() >= 1e-6 {
        return Err(format!(
            "`{id}` went from {from} to {now}, not {target}: {MAX_PRESSES} presses at the most"
        ));
    }
    if !inside(now) {
        return Err(format!(
            "`{id}` stops at {now}, outside {lo}..{hi} granted in control.json: no setting there is {target}"
        ));
    }
    Ok((from, now))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;
    use vr_core::{Corner, Outcome};

    fn policy(json: &str) -> Policy {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn grants_are_read_short_or_long_and_fall_back() {
        let p = policy(
            r#"{"default": "deny", "grants": {"pit.fuel": {"mode": "auto", "max": 60},
                "adjust.*": "auto", "adjust.abs": "ask", "chat": "deny"}}"#,
        );
        assert_eq!(p.grant("pit.fuel").mode, Mode::Auto);
        assert_eq!(p.grant("pit.fuel").max, Some(60.0));
        assert_eq!(p.grant("adjust.brake_bias").mode, Mode::Auto);
        assert_eq!(p.grant("adjust.abs").mode, Mode::Ask);
        // Written grants go over the defaults; the rest fall to `default`.
        assert_eq!(p.grant("pit.tyres").mode, Mode::Auto);
        assert_eq!(p.grant("chat").mode, Mode::Deny);
        assert_eq!(p.grant("something").mode, Mode::Deny);
        let d = Policy::default();
        assert_eq!(d.grant("pit.fuel").mode, Mode::Auto);
        assert_eq!(d.grant("adjust.brake_bias").mode, Mode::Auto);
        assert_eq!(d.grant("record").mode, Mode::Auto);
        assert_eq!(d.grant("setup.install").mode, Mode::Auto);
        assert_eq!(d.grant("chat").mode, Mode::Ask);
        assert_eq!(d.grant("anything").mode, Mode::Ask);
        assert_eq!(p.per_minute, 30);
    }

    #[test]
    fn the_policy_decides_and_says_why() {
        let p = policy(
            r#"{"grants": {"pit.fuel": {"mode": "auto", "min": 0, "max": 60}, "chat": "deny",
                "pit.tyres": "ask"}}"#,
        );
        let fuel = |l| Command::PitFuel { litres: Some(l) };
        assert_eq!(p.allows(&fuel(60.0), false), Ok(()));
        assert_eq!(p.allows(&fuel(0.0), false), Ok(()));
        assert!(matches!(
            p.allows(&fuel(60.5), false),
            Err(Refusal::OutOfRange { .. })
        ));
        assert!(matches!(
            p.allows(&fuel(-0.5), true),
            Err(Refusal::OutOfRange { .. })
        ));
        let chat = Command::Chat { text: "hi".into() };
        assert_eq!(p.allows(&chat, true), Err(Refusal::Denied("chat".into())));
        let tyres = Command::PitTyres {
            corners: vec![Corner::Lf],
            kpa: None,
        };
        assert_eq!(
            p.allows(&tyres, false),
            Err(Refusal::NeedsYes("pit.tyres".into()))
        );
        assert_eq!(p.allows(&tyres, true), Ok(()));
        // Bypass: nobody to ask, but denied stays denied and limits hold.
        let b = Policy {
            bypass: true,
            ..p.clone()
        };
        assert_eq!(b.allows(&tyres, false), Ok(()));
        assert!(b.allows(&chat, false).is_err());
        assert!(b.allows(&fuel(61.0), false).is_err());
    }

    #[test]
    fn no_file_is_the_default_and_a_bad_one_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            Policy::load(&dir.path().join("none.json")).unwrap(),
            Policy::default()
        );
        let bad = dir.path().join("bad.json");
        std::fs::write(&bad, "{ not json").unwrap();
        assert!(Policy::load(&bad).is_err());
        // There but not readable (a folder): an error, not the default.
        assert!(Policy::load(dir.path()).is_err());
    }

    #[test]
    fn the_policy_goes_where_vr_control_says_else_beside_discovery() {
        assert_eq!(
            policy_path_from(Some("/x/c.json".into())),
            PathBuf::from("/x/c.json")
        );
        let default = crate::discovery_path().with_file_name("control.json");
        assert_eq!(policy_path_from(Some("".into())), default);
        assert_eq!(policy_path_from(None), default);
        assert_eq!(
            policy_path(),
            policy_path_from(std::env::var_os("VR_CONTROL"))
        );
    }

    #[test]
    fn limits_hold_for_tyre_pressures_and_settings_too() {
        let p = policy(
            r#"{"grants": {"pit.tyres": {"mode": "auto", "max": 180},
                "adjust.brake_bias": {"mode": "auto", "min": 50}}}"#,
        );
        let tyres = |kpa| Command::PitTyres {
            corners: vec![Corner::Lf],
            kpa,
        };
        assert_eq!(p.allows(&tyres(Some(180.0)), false), Ok(()));
        assert_eq!(p.allows(&tyres(None), false), Ok(()));
        assert_eq!(
            p.allows(&tyres(Some(181.0)), false),
            Err(Refusal::OutOfRange {
                cap: "pit.tyres".into(),
                value: 181.0,
                min: None,
                max: Some(180.0),
            })
        );
        let bias = |value| Command::Adjust {
            id: "brake_bias".into(),
            value,
        };
        assert_eq!(p.allows(&bias(50.0), false), Ok(()));
        assert_eq!(
            p.allows(&bias(49.5), false),
            Err(Refusal::OutOfRange {
                cap: "adjust.brake_bias".into(),
                value: 49.5,
                min: Some(50.0),
                max: None,
            })
        );
    }

    /// A setting that steps by `step` on each press.
    struct Stepper {
        value: Rc<Cell<f64>>,
        step: f64,
        pressed: Rc<Cell<usize>>,
    }

    impl Keys for Stepper {
        fn press(&mut self, key: &str) -> Result<(), ControlError> {
            self.pressed.set(self.pressed.get() + 1);
            match key {
                "up" => self.value.set(self.value.get() + self.step),
                "down" => self.value.set(self.value.get() - self.step),
                _ => {}
            }
            Ok(())
        }
    }

    // Keys hold `Rc`: tests run them on one thread.
    unsafe impl Send for Stepper {}

    const ANY: (f64, f64) = (f64::NEG_INFINITY, f64::INFINITY);

    #[test]
    fn a_rounded_setting_stays_within_the_range_granted() {
        let stepper = |at: f64, step: f64| {
            let value = Rc::new(Cell::new(at));
            let k = Stepper {
                value: value.clone(),
                step,
                pressed: Rc::new(Cell::new(0)),
            };
            (k, value)
        };
        // 55 lies between 54.5 and 55.5; 55.5 is past the max, so 54.5 stays.
        let (mut k, value) = stepper(54.5, 1.0);
        let v = value.clone();
        let read = move |_: &str| Some(v.get());
        assert_eq!(
            adjust(
                &mut k,
                &binding(),
                "bb",
                55.0,
                (50.0, 55.0),
                &read,
                Duration::ZERO
            ),
            Ok((54.5, 54.5))
        );
        assert_eq!(value.get(), 54.5);
        // Without the max, the tie keeps the one there too...
        assert_eq!(
            adjust(&mut k, &binding(), "bb", 55.0, ANY, &read, Duration::ZERO),
            Ok((54.5, 55.5))
        );
        // ...and from below the min, the one inside wins though farther.
        let (mut k, value) = stepper(49.8, 1.0);
        let read = move |_: &str| Some(value.get());
        assert_eq!(
            adjust(
                &mut k,
                &binding(),
                "bb",
                50.1,
                (50.0, 55.0),
                &read,
                Duration::ZERO
            ),
            Ok((49.8, 50.8))
        );
        // Exactly on the bounds counts as inside.
        let (mut k, value) = stepper(54.0, 1.0);
        let read = move |_: &str| Some(value.get());
        assert_eq!(
            adjust(
                &mut k,
                &binding(),
                "bb",
                55.0,
                (50.0, 55.0),
                &read,
                Duration::ZERO
            ),
            Ok((54.0, 55.0))
        );
        // ...and on the min.
        let (mut k, value) = stepper(51.0, 1.0);
        let read = move |_: &str| Some(value.get());
        assert_eq!(
            adjust(
                &mut k,
                &binding(),
                "bb",
                49.6,
                (50.0, 55.0),
                &read,
                Duration::ZERO
            ),
            Ok((51.0, 50.0))
        );
        // Nothing inside to stop at: said, not done.
        let (mut k, value) = stepper(56.0, 2.0);
        let read = move |_: &str| Some(value.get());
        assert_eq!(
            adjust(&mut k, &binding(), "bb", 55.0, (54.5, 55.5), &read, Duration::ZERO),
            Err("`bb` stops at 54, outside 54.5..55.5 granted in control.json: no setting there is 55".into())
        );
    }

    fn binding() -> Binding {
        Binding {
            up: "up".into(),
            down: "down".into(),
        }
    }

    #[test]
    fn a_setting_is_pressed_to_its_value() {
        let value = Rc::new(Cell::new(54.0));
        let pressed = Rc::new(Cell::new(0));
        let mut k = Stepper {
            value: value.clone(),
            step: 0.5,
            pressed: pressed.clone(),
        };
        let v = value.clone();
        let read = move |_: &str| Some(v.get());
        assert_eq!(
            adjust(&mut k, &binding(), "bb", 55.5, ANY, &read, Duration::ZERO),
            Ok((54.0, 55.5))
        );
        assert_eq!(pressed.get(), 3);
        assert_eq!(
            adjust(&mut k, &binding(), "bb", 54.5, ANY, &read, Duration::ZERO),
            Ok((55.5, 54.5))
        );
        assert_eq!(pressed.get(), 5);
        // Already there: nothing pressed.
        assert_eq!(
            adjust(&mut k, &binding(), "bb", 54.5, ANY, &read, Duration::ZERO),
            Ok((54.5, 54.5))
        );
        assert_eq!(pressed.get(), 5);
    }

    #[test]
    fn a_coarser_step_stops_at_the_nearest() {
        let value = Rc::new(Cell::new(54.0));
        let pressed = Rc::new(Cell::new(0));
        let mut k = Stepper {
            value: value.clone(),
            step: 1.0,
            pressed: pressed.clone(),
        };
        let v = value.clone();
        let read = move |_: &str| Some(v.get());
        // 55.4 is nearer 55 than 56.
        assert_eq!(
            adjust(&mut k, &binding(), "bb", 55.4, ANY, &read, Duration::ZERO),
            Ok((54.0, 55.0))
        );
        // 56.6 is nearer 57 than 56.
        assert_eq!(
            adjust(&mut k, &binding(), "bb", 56.6, ANY, &read, Duration::ZERO),
            Ok((55.0, 57.0))
        );
        assert_eq!(pressed.get(), 5);
        // Halfway between two steps: one press, and it stays there.
        let value = Rc::new(Cell::new(54.0));
        let pressed = Rc::new(Cell::new(0));
        let mut k = Stepper {
            value: value.clone(),
            step: 0.5,
            pressed: pressed.clone(),
        };
        let read = move |_: &str| Some(value.get());
        assert_eq!(
            adjust(&mut k, &binding(), "bb", 54.25, ANY, &read, Duration::ZERO),
            Ok((54.0, 54.5))
        );
        assert_eq!(pressed.get(), 1);
        // Keys the other way round: said at the first press, not pressed on.
        let value = Rc::new(Cell::new(54.0));
        let pressed = Rc::new(Cell::new(0));
        let mut k = Stepper {
            value: value.clone(),
            step: -0.5,
            pressed: pressed.clone(),
        };
        let v = value.clone();
        let read = move |_: &str| Some(v.get());
        let e = adjust(&mut k, &binding(), "bb", 55.0, ANY, &read, Duration::ZERO).unwrap_err();
        assert_eq!(
            e,
            "`bb` moved away from 55 on `up` (54 -> 53.5): are up and down swapped in control.json?"
        );
        assert_eq!((pressed.get(), value.get()), (1, 53.5));
        // Too far for the presses allowed: said, not done.
        let value = Rc::new(Cell::new(50.0));
        let mut k = Stepper {
            value: value.clone(),
            step: 0.1,
            pressed: Rc::new(Cell::new(0)),
        };
        let read = move |_: &str| Some(value.get());
        let e = adjust(&mut k, &binding(), "bb", 55.0, ANY, &read, Duration::ZERO).unwrap_err();
        assert!(
            e.starts_with("`bb` went from 50 to 54")
                && e.ends_with("not 55: 40 presses at the most"),
            "{e}"
        );
    }

    #[test]
    fn a_key_that_does_nothing_or_a_setting_not_shown_is_said() {
        let value = Rc::new(Cell::new(3.0));
        let mut k = Stepper {
            value: value.clone(),
            step: 0.0,
            pressed: Rc::new(Cell::new(0)),
        };
        let v = value.clone();
        let read = move |_: &str| Some(v.get());
        let e = adjust(&mut k, &binding(), "tc", 5.0, ANY, &read, Duration::ZERO).unwrap_err();
        assert!(e.contains("did not move"), "{e}");
        let e = adjust(
            &mut k,
            &binding(),
            "tc",
            5.0,
            ANY,
            &|_| None,
            Duration::ZERO,
        )
        .unwrap_err();
        assert!(e.contains("does not show"), "{e}");
        // A billionth is a move; less is none.
        let value = Rc::new(Cell::new(0.0));
        let pressed = Rc::new(Cell::new(0));
        let mut k = Stepper {
            value: value.clone(),
            step: 1e-9,
            pressed: pressed.clone(),
        };
        let read = move |_: &str| Some(value.get());
        assert!(adjust(&mut k, &binding(), "tc", 1.0, ANY, &read, Duration::ZERO).is_err());
        assert!(pressed.get() > 1, "{}", pressed.get());
    }

    #[test]
    fn the_last_press_allowed_landing_on_the_target_is_done() {
        let value = Rc::new(Cell::new(0.0));
        let mut k = Stepper {
            value: value.clone(),
            step: 1.0,
            pressed: Rc::new(Cell::new(0)),
        };
        let read = move |_: &str| Some(value.get());
        let last = MAX_PRESSES as f64;
        assert_eq!(
            adjust(&mut k, &binding(), "bb", last, ANY, &read, Duration::ZERO),
            Ok((0.0, last))
        );
    }

    #[test]
    fn a_millionth_away_is_pressed_for_and_less_is_there() {
        let value = Rc::new(Cell::new(0.0));
        let pressed = Rc::new(Cell::new(0));
        let mut k = Stepper {
            value: value.clone(),
            step: 1.0,
            pressed: pressed.clone(),
        };
        let v = value.clone();
        let read = move |_: &str| Some(v.get());
        assert_eq!(
            adjust(&mut k, &binding(), "bb", 0.9e-6, ANY, &read, Duration::ZERO),
            Ok((0.0, 0.0))
        );
        assert_eq!(pressed.get(), 0);
        // Up past it to 1, and back to the nearer 0.
        assert_eq!(
            adjust(&mut k, &binding(), "bb", 1e-6, ANY, &read, Duration::ZERO),
            Ok((0.0, 0.0))
        );
        assert_eq!(pressed.get(), 2);
    }

    struct Fake(Rc<Cell<usize>>);
    unsafe impl Send for Fake {}
    impl Controller for Fake {
        fn game(&self) -> &str {
            "fake"
        }
        fn supports(&self, cmd: &Command) -> bool {
            !matches!(cmd, Command::Adjust { .. })
        }
        fn send(&mut self, _: &Command) -> Result<Outcome, ControlError> {
            self.0.set(self.0.get() + 1);
            Ok(Outcome {
                sent: true,
                detail: "done".into(),
            })
        }
    }

    /// A game that takes whole litres.
    struct Whole(Rc<Cell<usize>>);
    unsafe impl Send for Whole {}
    impl Controller for Whole {
        fn game(&self) -> &str {
            "whole"
        }
        fn supports(&self, _: &Command) -> bool {
            true
        }
        fn send(&mut self, _: &Command) -> Result<Outcome, ControlError> {
            self.0.set(self.0.get() + 1);
            Ok(Outcome {
                sent: true,
                detail: "done".into(),
            })
        }
        fn as_sent(&self, cmd: &Command) -> Command {
            match cmd {
                Command::PitFuel { litres } => Command::PitFuel {
                    litres: litres.map(f64::round),
                },
                other => other.clone(),
            }
        }
    }

    #[test]
    fn limits_hold_for_the_value_the_game_is_sent() {
        let sent = Rc::new(Cell::new(0));
        let p =
            policy(r#"{"default": "auto", "grants": {"pit.fuel": {"mode": "auto", "max": 32.6}}}"#);
        let mut c = Control::new(p, Some(Box::new(Whole(sent.clone()))), None);
        let fuel = |l| ControlRequest {
            command: Command::PitFuel { litres: Some(l) },
            confirmed: false,
            dry_run: false,
        };
        let none = |_: &str| None;
        // 32.6 is allowed, but the game would be sent 33.
        let e = c.run(&fuel(32.6), &none, None).unwrap_err();
        assert_eq!(
            e,
            ControlFailure::Refused(Refusal::OutOfRange {
                cap: "pit.fuel".into(),
                value: 33.0,
                min: None,
                max: Some(32.6),
            })
        );
        assert_eq!(sent.get(), 0);
        // 32.4 goes as 32: inside.
        assert!(c.run(&fuel(32.4), &none, None).unwrap().done);
        assert_eq!(sent.get(), 1);
        // A command the game does not take is not rounded by it.
        let mut c = Control::new(
            policy(r#"{"default": "auto", "grants": {"pit.fuel": {"mode": "auto", "max": 32.6}}}"#),
            Some(Box::new(Fake(sent.clone()))),
            None,
        );
        assert!(c.run(&fuel(32.6), &none, None).unwrap().done);
    }

    #[test]
    fn every_outcome_but_a_dry_run_is_written_down() {
        let dir = tempfile::tempdir().unwrap();
        let log = log_path(&dir.path().join("control.json"));
        assert_eq!(log, dir.path().join("control-log.jsonl"));
        let p = policy(r#"{"default": "auto", "grants": {"chat": "deny"}}"#);
        let mut c =
            Control::new(p, Some(Box::new(Fake(Rc::new(Cell::new(0))))), None).logged(log.clone());
        let req = |command, dry_run| ControlRequest {
            command,
            confirmed: false,
            dry_run,
        };
        let none = |_: &str| None;
        c.run(&req(Command::PitClear, true), &none, None).unwrap();
        assert!(!log.exists());
        c.run(&req(Command::PitClear, false), &none, None).unwrap();
        let chat = Command::Chat { text: "hi".into() };
        c.run(&req(chat, false), &none, None).unwrap_err();
        let lines: Vec<serde_json::Value> = std::fs::read_to_string(&log)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["capability"], "pit.clear");
        assert_eq!(lines[0]["done"], true);
        assert_eq!(lines[0]["detail"], "done");
        assert!(lines[0]["at_ms"].as_i64().unwrap() > 1_700_000_000_000);
        assert_eq!(lines[1]["capability"], "chat");
        assert_eq!(lines[1]["done"], false);
        assert_eq!(lines[1]["command"]["text"], "hi");
        assert!(lines[1]["detail"].as_str().unwrap().contains("chat"));
    }

    #[test]
    fn requests_go_to_the_game_under_the_policy() {
        let sent = Rc::new(Cell::new(0));
        let p = policy(r#"{"default": "auto", "per_minute": 2}"#);
        let mut c = Control::new(p, Some(Box::new(Fake(sent.clone()))), None);
        let req = |command, dry_run| ControlRequest {
            command,
            confirmed: false,
            dry_run,
        };
        let none = |_: &str| None;
        let r = c.run(&req(Command::PitClear, true), &none, None).unwrap();
        assert_eq!(
            (r.done, r.detail.as_str()),
            (false, "would: pit requests cleared")
        );
        assert_eq!(sent.get(), 0);
        let r = c.run(&req(Command::PitClear, false), &none, None).unwrap();
        assert_eq!((r.done, r.capability.as_str()), (true, "pit.clear"));
        c.run(&req(Command::PitNoFuel, false), &none, None).unwrap();
        let e = c
            .run(&req(Command::PitNoFuel, false), &none, None)
            .unwrap_err();
        assert_eq!(e, ControlFailure::Refused(Refusal::TooMany(2)));
        assert_eq!(e.to_string(), "too many commands: 2 a minute at the most");
        assert_eq!(sent.get(), 2);
        let e = c
            .run(
                &req(
                    Command::Adjust {
                        id: "abs".into(),
                        value: 2.0,
                    },
                    false,
                ),
                &none,
                None,
            )
            .unwrap_err()
            .to_string();
        assert!(e.contains("no key binding for `abs`"), "{e}");
        let mut none_game = Control::new(policy(r#"{"default": "auto"}"#), None, None);
        let e = none_game
            .run(&req(Command::PitClear, false), &none, None)
            .unwrap_err();
        assert_eq!(
            e,
            ControlFailure::Unable("this game cannot do `pit.clear`".into())
        );
    }

    #[test]
    fn a_lock_being_deleted_is_still_held() {
        use std::io::ErrorKind;
        assert!(Lock::held(ErrorKind::AlreadyExists));
        assert!(Lock::held(ErrorKind::PermissionDenied));
        assert!(!Lock::held(ErrorKind::NotFound));
        assert!(!Lock::held(ErrorKind::Other));
    }

    #[test]
    fn a_lock_is_waited_for_then_gone_without_and_a_stale_one_taken() {
        let dir = tempfile::tempdir().unwrap();
        let of = dir.path().join("h.json");
        let first = Lock::take(&of);
        assert_eq!(
            first.0.as_deref(),
            Some(of.with_extension("lock").as_path())
        );
        // Held: waited for, then gone on without it.
        let t = std::time::Instant::now();
        assert_eq!(Lock::take(&of).0, None);
        assert!(t.elapsed() >= Lock::WAIT, "{:?}", t.elapsed());
        // Left by a process that died: taken.
        let old = std::time::SystemTime::now() - Lock::STALE - Duration::from_secs(5);
        std::fs::File::options()
            .write(true)
            .open(of.with_extension("lock"))
            .unwrap()
            .set_modified(old)
            .unwrap();
        assert!(Lock::take(&of).0.is_some());
        // None can be made: gone on without one at once.
        let t = std::time::Instant::now();
        assert_eq!(Lock::take(&dir.path().join("no").join("h.json")).0, None);
        assert!(t.elapsed() < Lock::WAIT, "{:?}", t.elapsed());
        drop(first);
    }

    #[test]
    fn the_limit_holds_across_processes_sharing_the_history() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("control.json");
        let path = history_path(&file);
        assert_eq!(path, dir.path().join("control-history.json"));
        let p = policy(r#"{"per_minute": 2}"#);
        let mut a = Control::new(p.clone(), None, None).shared(path.clone());
        let mut b = Control::new(p.clone(), None, None).shared(path.clone());
        assert_eq!(a.throttle_at(1_000_000), Ok(()));
        assert_eq!(b.throttle_at(1_000_100), Ok(()));
        assert_eq!(a.throttle_at(1_000_200), Err(Refusal::TooMany(2)));
        // A minute after the first, one more.
        assert_eq!(
            b.throttle_at(1_000_000 + MINUTE_MS - 1),
            Err(Refusal::TooMany(2))
        );
        assert_eq!(b.throttle_at(1_000_000 + MINUTE_MS), Ok(()));
        let kept: Vec<i64> = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(kept, [1_000_100, 1_000_000 + MINUTE_MS]);
        // Unshared, each counts its own.
        let mut c = Control::new(p, None, None);
        assert_eq!(c.throttle_at(1_000_200), Ok(()));
        // A broken history counts as none.
        std::fs::write(&path, "not json").unwrap();
        assert_eq!(a.throttle_at(2_000_000), Ok(()));
        // A lock left by a process that died is taken over; one held is
        // waited for.
        let lock = path.with_extension("lock");
        std::fs::write(&lock, "").unwrap();
        let old = std::time::SystemTime::now() - Duration::from_secs(60);
        std::fs::File::options()
            .write(true)
            .open(&lock)
            .unwrap()
            .set_modified(old)
            .unwrap();
        assert_eq!(a.throttle_at(4_000_000), Ok(()));
        assert!(!lock.exists(), "released");
        // Many at once: exactly the limit gets through.
        std::fs::remove_file(&path).unwrap();
        let p = policy(r#"{"per_minute": 5}"#);
        let passed: usize = std::thread::scope(|s| {
            let all: Vec<_> = (0..16)
                .map(|_| {
                    let (p, path) = (p.clone(), path.clone());
                    s.spawn(move || {
                        let mut c = Control::new(p, None, None).shared(path);
                        usize::from(c.throttle_at(3_000_000).is_ok())
                    })
                })
                .collect();
            all.into_iter().map(|h| h.join().unwrap()).sum()
        });
        assert_eq!(passed, 5);
    }

    #[test]
    fn settings_go_by_keys_when_bound() {
        let value = Rc::new(Cell::new(2.0));
        let k = Stepper {
            value: value.clone(),
            step: 1.0,
            pressed: Rc::new(Cell::new(0)),
        };
        let p = policy(
            r#"{"default": "auto", "keys": {"traction_control": {"up": "up", "down": "down"}}}"#,
        );
        let mut c = Control::new(p, None, Some(Box::new(k)));
        let v = value.clone();
        let read = move |_: &str| Some(v.get());
        let r = c
            .run(
                &ControlRequest {
                    command: Command::Adjust {
                        id: "traction_control".into(),
                        value: 4.0,
                    },
                    confirmed: false,
                    dry_run: false,
                },
                &read,
                None,
            )
            .unwrap();
        assert_eq!((r.from, r.to), (Some(2.0), Some(4.0)));
    }

    #[test]
    fn setups_are_listed_and_new_ones_put_beside_them_never_over_one() {
        let dir = tempfile::tempdir().unwrap();
        let car = dir.path().join("car");
        std::fs::create_dir_all(car.join("vr/deep/er/est")).unwrap();
        std::fs::write(car.join("race.sto"), "race").unwrap();
        std::fs::write(car.join("notes.txt"), "no").unwrap();
        std::fs::write(car.join("vr/quali.STO"), "q").unwrap();
        std::fs::write(car.join("vr/deep/er/est/far.sto"), "far").unwrap();
        let src = dir.path().join("sprint.sto");
        std::fs::write(&src, "sprint").unwrap();
        let synth = vr_replay::SynthController {
            setups: Some(car.clone()),
            ..Default::default()
        };
        let mut c = Control::new(Policy::default(), Some(Box::new(synth)), None);
        let names = |c: &Control| {
            let l = c.setups(None).unwrap();
            l.files.iter().map(|f| f.name.clone()).collect::<Vec<_>>()
        };
        let l = c.setups(None).unwrap();
        assert_eq!((l.game.as_str(), l.loaded.as_deref()), ("synthetic", None));
        assert_eq!(l.dir, car.display().to_string());
        assert_eq!(
            names(&c),
            ["race.sto", "vr/quali.STO"],
            "3 folders down at most"
        );
        assert_eq!(l.files[0].bytes, 4);
        assert!(l.files[0].modified_ms.is_some_and(|m| m > 0));

        let none = |_: &str| None;
        let install = |name: Option<&str>, dry_run| ControlRequest {
            command: Command::SetupInstall {
                from: src.display().to_string(),
                name: name.map(str::to_string),
            },
            confirmed: false,
            dry_run,
        };
        let r = c.run(&install(None, true), &none, None).unwrap();
        assert_eq!(
            (r.done, r.detail.as_str(), r.capability.as_str()),
            (
                false,
                "would: setup sprint.sto among the car's setups",
                "setup.install"
            )
        );
        assert_eq!(names(&c).len(), 2, "a dry run puts nothing");
        let r = c.run(&install(None, false), &none, None).unwrap();
        assert!(r.done);
        assert_eq!(
            r.detail,
            format!("setup put in {}", car.join("sprint.sto").display())
        );
        assert_eq!(
            std::fs::read_to_string(car.join("sprint.sto")).unwrap(),
            "sprint"
        );
        let r = c
            .run(&install(Some("vr/new/b.sto"), false), &none, None)
            .unwrap();
        assert!(r.done);
        assert_eq!(
            names(&c),
            ["race.sto", "sprint.sto", "vr/new/b.sto", "vr/quali.STO"]
        );
        let e = c
            .run(&install(None, false), &none, None)
            .unwrap_err()
            .to_string();
        assert!(e.contains("is there already"), "{e}");
        assert_eq!(
            std::fs::read_to_string(car.join("sprint.sto")).unwrap(),
            "sprint"
        );
        for (bad, why) in [
            ("../out.sto", "a name under the car's folder"),
            ("/abs.sto", "a name under the car's folder"),
            ("a\\b.sto", "a name under the car's folder"),
            ("x.txt", "setups are .sto files"),
        ] {
            let e = c
                .run(&install(Some(bad), false), &none, None)
                .unwrap_err()
                .to_string();
            assert!(e.contains(why), "{bad}: {e}");
        }
        let missing = ControlRequest {
            command: Command::SetupInstall {
                from: dir.path().join("nope.sto").display().to_string(),
                name: None,
            },
            confirmed: false,
            dry_run: false,
        };
        let e = c.run(&missing, &none, None).unwrap_err().to_string();
        assert!(e.starts_with("no file "), "{e}");

        // Denied, or no game with setup files.
        let mut denied = Control::new(
            policy(r#"{"grants": {"setup.*": "deny"}}"#),
            Some(Box::new(vr_replay::SynthController::default())),
            None,
        );
        let e = denied.run(&install(None, false), &none, None).unwrap_err();
        assert_eq!(
            e,
            ControlFailure::Refused(Refusal::Denied("setup.install".into()))
        );
        let nothing = Control::default();
        assert_eq!(
            nothing.setups(None).unwrap_err(),
            "no game that takes commands"
        );
    }
}
