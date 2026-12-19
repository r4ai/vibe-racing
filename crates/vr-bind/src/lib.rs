//! One set of button assignments for every game. A profile is kept as JSON
//! under `%LOCALAPPDATA%\vibe-racing\bindings` (`VR_BINDINGS` overrides);
//! the games' files are found under `VR_DOCUMENTS`, else the user's
//! Documents. Each game's adapter reads and writes its own controls file,
//! and the games whose files cannot be written get the steps to do by hand.
//!
//! `vr bind` and the studio both work through this crate, so what one
//! writes the other reads.

use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use serde::Serialize;
use vr_core::bind::{self, AxisInput, Input, Usb};
/// The profile's model, for the frontends that know no game.
pub use vr_core::bind::{Action, Axis, Change, Device, GuideStep, Problem, Profile, Skipped};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[cfg_attr(feature = "clap", derive(clap::ValueEnum))]
#[serde(rename_all = "snake_case")]
pub enum Game {
    /// Assetto Corsa (`cfg\controls.ini`).
    Ac,
    /// Assetto Corsa Competizione (`Config\controls.json`).
    Acc,
    /// Assetto Corsa EVO (by hand).
    Evo,
    /// iRacing (by hand: `controls.cfg` is binary).
    Iracing,
    /// F1 25 (by hand: the save is encrypted).
    F1,
}

impl Game {
    pub const ALL: [Game; 5] = [Game::Ac, Game::Acc, Game::Evo, Game::Iracing, Game::F1];

    pub fn id(self) -> &'static str {
        match self {
            Game::Ac => "ac",
            Game::Acc => "acc",
            Game::Evo => "evo",
            Game::Iracing => "iracing",
            Game::F1 => "f1",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Game::Ac => "Assetto Corsa",
            Game::Acc => "Assetto Corsa Competizione",
            Game::Evo => "Assetto Corsa EVO",
            Game::Iracing => "iRacing",
            Game::F1 => "F1 25",
        }
    }

    /// The controls file, for the games whose file is written.
    pub fn file(self, documents: &Path) -> Option<PathBuf> {
        match self {
            Game::Ac => Some(vr_ac::bindings::controls_path(documents)),
            Game::Acc => Some(vr_acc::bindings::controls_path(documents)),
            _ => None,
        }
    }

    /// Whether the game has the action at all.
    pub fn has(self, a: Action) -> bool {
        match self {
            Game::Ac => vr_ac::bindings::section(a).is_some(),
            Game::Acc => vr_acc::bindings::code(a).is_some(),
            Game::Evo => vr_ac::bindings::evo_menu(a).is_some(),
            Game::Iracing => vr_iracing::bindings::menu(a).is_some(),
            Game::F1 => vr_f1::bindings::menu(a).is_some(),
        }
    }

    /// Whether the game has the axis (F1 25 has no handbrake).
    pub fn has_axis(self, a: Axis) -> bool {
        match self {
            Game::Ac | Game::Acc => true,
            Game::Evo => vr_ac::bindings::evo_axis_menu(a).is_some(),
            Game::Iracing => vr_iracing::bindings::axis_menu(a).is_some(),
            Game::F1 => vr_f1::bindings::axis_menu(a).is_some(),
        }
    }

    pub fn guide(self, p: &Profile) -> (Vec<GuideStep>, Vec<Skipped>) {
        match self {
            Game::Evo => bind::guide(p, vr_ac::bindings::evo_menu, vr_ac::bindings::evo_axis_menu),
            Game::Iracing => bind::guide(
                p,
                vr_iracing::bindings::menu,
                vr_iracing::bindings::axis_menu,
            ),
            Game::F1 => bind::guide(p, vr_f1::bindings::menu, vr_f1::bindings::axis_menu),
            Game::Ac | Game::Acc => (vec![], vec![]),
        }
    }

    pub fn read(self, text: &str, name: &str) -> anyhow::Result<bind::Read> {
        Ok(match self {
            Game::Ac => vr_ac::bindings::read(text, name),
            Game::Acc => vr_acc::bindings::read(text, name).map_err(anyhow::Error::msg)?,
            _ => bail!("{} の割り当てはファイルから読めない", self.title()),
        })
    }

    pub fn apply(self, text: &str, p: &Profile) -> anyhow::Result<bind::Applied> {
        Ok(match self {
            Game::Ac => vr_ac::bindings::apply(text, p),
            Game::Acc => vr_acc::bindings::apply(text, p).map_err(anyhow::Error::msg)?,
            _ => bail!("{} の割り当てはファイルに書けない", self.title()),
        })
    }
}

/// Something a profile assigns: a button action or an axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Control {
    Action(Action),
    Axis(Axis),
}

impl Control {
    /// The action or axis by its id (`gear_up`, `steer`).
    pub fn from_id(id: &str) -> Option<Control> {
        Action::from_id(id)
            .map(Control::Action)
            .or_else(|| Axis::from_id(id).map(Control::Axis))
    }

    pub fn id(self) -> &'static str {
        match self {
            Control::Action(a) => a.id(),
            Control::Axis(a) => a.id(),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Control::Action(a) => a.label(),
            Control::Axis(a) => a.label(),
        }
    }

    /// Whether `game` has it at all.
    pub fn in_game(self, game: Game) -> bool {
        match self {
            Control::Action(a) => game.has(a),
            Control::Axis(a) => game.has_axis(a),
        }
    }

    /// Its input in `p`, as typed (`wheel:6`).
    pub fn input(self, p: &Profile) -> Option<String> {
        match self {
            Control::Action(a) => p.buttons.get(&a).map(ToString::to_string),
            Control::Axis(a) => p.axes.get(&a).map(ToString::to_string),
        }
    }
}

/// The actions in the groups a driver looks for them in.
pub const GROUPS: [(&str, &[Action]); 6] = [
    ("シフト", &[Action::GearUp, Action::GearDown]),
    (
        "電子制御",
        &[
            Action::TcUp,
            Action::TcDown,
            Action::TcCutUp,
            Action::TcCutDown,
            Action::AbsUp,
            Action::AbsDown,
            Action::BiasFront,
            Action::BiasRear,
            Action::EngineMapUp,
            Action::EngineMapDown,
        ],
    ),
    (
        "車両",
        &[
            Action::PitLimiter,
            Action::Ignition,
            Action::Starter,
            Action::Drs,
            Action::Kers,
        ],
    ),
    (
        "ライト・ワイパー",
        &[
            Action::Headlights,
            Action::FlashLights,
            Action::RainLight,
            Action::Wipers,
            Action::IndicatorLeft,
            Action::IndicatorRight,
            Action::Horn,
        ],
    ),
    (
        "視点",
        &[
            Action::LookLeft,
            Action::LookRight,
            Action::LookBack,
            Action::Camera,
        ],
    ),
    (
        "表示",
        &[
            Action::MfdNext,
            Action::MfdPrev,
            Action::DisplayUp,
            Action::DisplayDown,
            Action::Pause,
        ],
    ),
];

/// Where profiles are kept.
pub fn store() -> PathBuf {
    store_at(std::env::var_os("VR_BINDINGS"))
}

fn store_at(var: Option<std::ffi::OsString>) -> PathBuf {
    var.map_or_else(
        || {
            dirs::data_local_dir()
                .unwrap_or_else(std::env::temp_dir)
                .join("vibe-racing")
                .join("bindings")
        },
        PathBuf::from,
    )
}

/// The user's Documents, where the games keep their controls
/// (`VR_DOCUMENTS` overrides).
pub fn documents() -> PathBuf {
    documents_at(std::env::var_os("VR_DOCUMENTS"))
}

fn documents_at(var: Option<std::ffi::OsString>) -> PathBuf {
    var.map(PathBuf::from)
        .or_else(dirs::document_dir)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn profile_path(store: &Path, name: &str) -> anyhow::Result<PathBuf> {
    if !bind::valid_id(name) {
        bail!("プロファイル名 `{name}` は英数字・- ・_ だけで");
    }
    Ok(store.join(format!("{name}.json")))
}

pub fn load(store: &Path, name: &str) -> anyhow::Result<Option<Profile>> {
    let path = profile_path(store, name)?;
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(Some(
            serde_json::from_str(&text).with_context(|| path.display().to_string())?,
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| path.display().to_string()),
    }
}

/// The profile kept under `name`, or an empty one by that name.
pub fn load_or_new(store: &Path, name: &str) -> anyhow::Result<Profile> {
    Ok(load(store, name)?.unwrap_or_else(|| Profile {
        name: name.to_string(),
        ..Default::default()
    }))
}

pub fn save(store: &Path, p: &Profile) -> anyhow::Result<PathBuf> {
    let path = profile_path(store, &p.name)?;
    std::fs::create_dir_all(store)?;
    write_atomic(
        &path,
        format!("{}\n", serde_json::to_string_pretty(p)?).as_bytes(),
    )?;
    Ok(path)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let tmp = path.with_extension("vr-tmp");
    std::fs::write(&tmp, bytes).with_context(|| tmp.display().to_string())?;
    std::fs::rename(&tmp, path).with_context(|| path.display().to_string())?;
    Ok(())
}

/// The names of the profiles kept, sorted.
pub fn names(store: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(store)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            (p.extension()? == "json").then(|| p.file_stem()?.to_str().map(str::to_string))?
        })
        .collect();
    out.sort();
    out
}

/// A game, where its controls are and whether they are written or set by
/// hand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GameRow {
    pub game: Game,
    pub title: &'static str,
    /// `write`: `apply` writes the file; `guide`: steps by hand.
    pub mode: &'static str,
    pub file: Option<PathBuf>,
    pub found: bool,
}

pub fn games(documents: &Path) -> Vec<GameRow> {
    Game::ALL
        .into_iter()
        .map(|g| {
            let file = g.file(documents);
            GameRow {
                game: g,
                title: g.title(),
                mode: if file.is_some() { "write" } else { "guide" },
                found: file.as_deref().is_some_and(Path::exists),
                file,
            }
        })
        .collect()
}

/// Reads a game's assignments into a profile named `name` (from `file`,
/// else where the game keeps it).
pub fn import(
    game: Game,
    file: Option<PathBuf>,
    documents: &Path,
    name: &str,
) -> anyhow::Result<bind::Read> {
    let path = file
        .or_else(|| game.file(documents))
        .with_context(|| format!("{} の割り当てはファイルから読めない", game.title()))?;
    let bytes = read_file(game, &path)?;
    let (text, _) = bind::decode(&bytes).map_err(anyhow::Error::msg)?;
    game.read(&text, name)
}

/// A game's controls file, or what to do when the game has not made it yet.
fn read_file(game: Game, path: &Path) -> anyhow::Result<Vec<u8>> {
    std::fs::read(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => anyhow::anyhow!(
            "{} が無い（{} を一度起動して操作設定を保存すると作られる）",
            path.display(),
            game.title()
        ),
        _ => anyhow::Error::new(e).context(path.display().to_string()),
    })
}

/// One game's answer to `apply`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GameResult {
    pub game: Game,
    /// The controls file (none: set by hand).
    pub file: Option<PathBuf>,
    /// Whether the file was written.
    pub written: bool,
    /// The copy kept of the file as it was.
    pub backup: Option<PathBuf>,
    pub changes: Vec<Change>,
    pub skipped: Vec<Skipped>,
    /// For games set by hand: what to press where.
    pub steps: Vec<GuideStep>,
    /// Why nothing could be done (the file is missing, unreadable...).
    pub error: Option<String>,
}

/// Writes (or with `dry_run` only works out) a profile into one game.
pub fn apply_one(
    game: Game,
    p: &Profile,
    file: Option<PathBuf>,
    documents: &Path,
    dry_run: bool,
) -> GameResult {
    let mut r = GameResult {
        game,
        file: file.or_else(|| game.file(documents)),
        written: false,
        backup: None,
        changes: vec![],
        skipped: vec![],
        steps: vec![],
        error: None,
    };
    let Some(path) = r.file.clone() else {
        (r.steps, r.skipped) = game.guide(p);
        return r;
    };
    let run = || -> anyhow::Result<(bind::Applied, Option<PathBuf>, bool)> {
        let bytes = read_file(game, &path)?;
        let (text, enc) = bind::decode(&bytes).map_err(anyhow::Error::msg)?;
        let out = game.apply(&text, p)?;
        if dry_run || out.changes.is_empty() {
            return Ok((out, None, false));
        }
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("controls");
        let backup = path.with_file_name(format!("{name}.vr-{stamp}.bak"));
        std::fs::copy(&path, &backup).with_context(|| backup.display().to_string())?;
        write_atomic(&path, &bind::encode(&out.text, enc))?;
        Ok((out, Some(backup), true))
    };
    match run() {
        Ok((out, backup, written)) => {
            r.changes = out.changes;
            r.skipped = out.skipped;
            r.backup = backup;
            r.written = written;
        }
        Err(e) => r.error = Some(format!("{e:#}")),
    }
    r
}

/// Sets `what` (an action or axis id) to `input` in a profile.
pub fn set(p: &mut Profile, what: &str, input: &str) -> anyhow::Result<()> {
    match control(what)? {
        Control::Action(a) => {
            let i: Input = input.parse().map_err(anyhow::Error::msg)?;
            p.buttons.insert(a, i);
        }
        Control::Axis(a) => {
            let i: AxisInput = input.parse().map_err(anyhow::Error::msg)?;
            p.axes.insert(a, i);
        }
    }
    Ok(())
}

/// Leaves `what` unbound; whether it was bound.
pub fn unset(p: &mut Profile, what: &str) -> anyhow::Result<bool> {
    Ok(match control(what)? {
        Control::Action(a) => p.buttons.remove(&a).is_some(),
        Control::Axis(a) => p.axes.remove(&a).is_some(),
    })
}

fn control(id: &str) -> anyhow::Result<Control> {
    Control::from_id(id)
        .with_context(|| format!("`{id}` は操作の名前ではない（vr bind show で一覧）"))
}

/// Adds a device, or renames one (and gives it a USB id when `usb` is
/// given).
pub fn set_device(p: &mut Profile, id: &str, name: &str, usb: Option<&str>) -> anyhow::Result<()> {
    if !bind::valid_id(id) {
        bail!("デバイス ID `{id}` は英数字・- ・_ だけで");
    }
    let usb: Option<Usb> = usb
        .map(str::parse)
        .transpose()
        .map_err(anyhow::Error::msg)?;
    match p.devices.iter_mut().find(|d| d.id == id) {
        Some(d) => {
            d.name = name.to_string();
            if usb.is_some() {
                d.usb = usb;
            }
        }
        None => p.devices.push(Device {
            id: id.to_string(),
            name: name.to_string(),
            usb,
            instance: None,
        }),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const AC: &str = "[HEADER]\nINPUT_METHOD=WHEEL\n[CONTROLLERS]\nCON0=Wheel\nPGUID0=0D6016D0-0000-0000-0000-504944564944\n[GEARUP]\nJOY=0\nBUTTON=4\n";

    fn profile() -> Profile {
        let mut p = Profile {
            name: "gt3".into(),
            devices: vec![Device {
                id: "wheel".into(),
                name: "Wheel".into(),
                usb: None,
                instance: None,
            }],
            ..Default::default()
        };
        set(&mut p, "gear_up", "wheel:6").unwrap();
        set(&mut p, "steer", "wheel:x").unwrap();
        p
    }

    #[test]
    fn profiles_are_kept_by_name() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load(dir.path(), "gt3").unwrap().is_none());
        assert_eq!(
            load_or_new(dir.path(), "gt3").unwrap(),
            Profile {
                name: "gt3".into(),
                ..Default::default()
            }
        );
        let p = profile();
        let path = save(dir.path(), &p).unwrap();
        assert_eq!(path, dir.path().join("gt3.json"));
        assert_eq!(load(dir.path(), "gt3").unwrap(), Some(p.clone()));
        assert_eq!(load_or_new(dir.path(), "gt3").unwrap(), p);
        assert_eq!(names(dir.path()), vec!["gt3".to_string()]);
        assert!(
            save(
                dir.path(),
                &Profile {
                    name: "../x".into(),
                    ..Default::default()
                }
            )
            .is_err()
        );
        std::fs::write(dir.path().join("bad.json"), "{").unwrap();
        assert!(load(dir.path(), "bad").is_err());
        std::fs::write(dir.path().join("note.txt"), "").unwrap();
        assert_eq!(
            names(dir.path()),
            vec!["bad".to_string(), "gt3".to_string()]
        );
    }

    #[test]
    fn the_environment_says_where_things_are() {
        assert_eq!(store_at(Some("B".into())), PathBuf::from("B"));
        assert!(store_at(None).ends_with("vibe-racing/bindings"));
        assert_eq!(documents_at(Some("D".into())), PathBuf::from("D"));
        assert_ne!(documents_at(None), PathBuf::new());
        assert_eq!(store(), store_at(std::env::var_os("VR_BINDINGS")));
        assert_eq!(documents(), documents_at(std::env::var_os("VR_DOCUMENTS")));
    }

    #[test]
    fn a_profile_that_cannot_be_read_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("x.json")).unwrap();
        assert!(load(dir.path(), "x").is_err());
    }

    #[test]
    fn set_and_unset_take_action_and_axis_ids() {
        let mut p = profile();
        assert_eq!(p.buttons[&Action::GearUp].to_string(), "wheel:6");
        assert_eq!(p.axes[&Axis::Steer].to_string(), "wheel:x");
        assert!(set(&mut p, "gear_up", "wheel:0").is_err());
        assert!(set(&mut p, "steer", "wheel:6").is_err());
        assert!(set(&mut p, "warp", "wheel:6").is_err());
        assert!(unset(&mut p, "gear_up").unwrap());
        assert!(!unset(&mut p, "gear_up").unwrap());
        assert!(unset(&mut p, "steer").unwrap());
        assert!(unset(&mut p, "warp").is_err());
    }

    #[test]
    fn controls_are_actions_and_axes() {
        assert_eq!(
            Control::from_id("gear_up"),
            Some(Control::Action(Action::GearUp))
        );
        assert_eq!(Control::from_id("steer"), Some(Control::Axis(Axis::Steer)));
        assert_eq!(Control::from_id("warp"), None);
        assert!(Control::Axis(Axis::Handbrake).in_game(Game::Acc));
        assert!(!Control::Axis(Axis::Handbrake).in_game(Game::F1));
        assert!(Control::Action(Action::GearUp).in_game(Game::Ac));
        assert!(!Control::Action(Action::Wipers).in_game(Game::Ac));
        assert_eq!(Control::Axis(Axis::Brake).id(), "brake");
        assert_eq!(Control::Action(Action::GearUp).id(), "gear_up");
        assert_eq!(Control::Action(Action::GearUp).label(), "シフトアップ");
        assert_eq!(Control::Axis(Axis::Brake).label(), "ブレーキ");
        let p = profile();
        assert_eq!(
            Control::Action(Action::GearUp).input(&p).as_deref(),
            Some("wheel:6")
        );
        assert_eq!(
            Control::Axis(Axis::Steer).input(&p).as_deref(),
            Some("wheel:x")
        );
        assert_eq!(Control::Axis(Axis::Brake).input(&p), None);
        let e = unset(&mut profile(), "warp").unwrap_err();
        assert_eq!(
            e.to_string(),
            "`warp` は操作の名前ではない（vr bind show で一覧）"
        );
    }

    #[test]
    fn devices_are_added_and_renamed() {
        let mut p = profile();
        set_device(&mut p, "pedals", "Pedals", Some("1DD2:1000")).unwrap();
        assert_eq!(p.devices.len(), 2);
        assert_eq!(p.devices[1].usb.unwrap().to_string(), "1DD2:1000");
        set_device(&mut p, "pedals", "New pedals", None).unwrap();
        assert_eq!(p.devices.len(), 2);
        assert_eq!(p.devices[1].name, "New pedals");
        assert_eq!(p.devices[1].usb.unwrap().to_string(), "1DD2:1000");
        set_device(&mut p, "wheel", "Wheel", Some("16D0:0D60")).unwrap();
        assert_eq!(p.devices[0].usb.unwrap().to_string(), "16D0:0D60");
        assert!(set_device(&mut p, "a b", "x", None).is_err());
        assert!(set_device(&mut p, "x", "x", Some("nope")).is_err());
        assert_eq!(p.devices.len(), 2);
    }

    #[test]
    fn apply_keeps_the_old_file_and_writes_the_new_one() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("controls.ini");
        std::fs::write(&file, AC).unwrap();
        let p = profile();

        let dry = apply_one(Game::Ac, &p, Some(file.clone()), dir.path(), true);
        assert_eq!(dry.error, None);
        assert_eq!(dry.changes.len(), 2);
        assert!(!dry.written);
        assert_eq!(dry.backup, None);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), AC);

        let r = apply_one(Game::Ac, &p, Some(file.clone()), dir.path(), false);
        assert!(r.written);
        let backup = r.backup.clone().unwrap();
        assert!(
            backup
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("controls.ini.vr-")
        );
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), AC);
        let now = std::fs::read_to_string(&file).unwrap();
        assert!(now.contains("[GEARUP]\nJOY=0\nBUTTON=5\n"), "{now}");
        assert_eq!(r.changes, dry.changes);

        let again = apply_one(Game::Ac, &p, Some(file.clone()), dir.path(), false);
        assert!(!again.written);
        assert_eq!(again.backup, None);
        assert!(again.changes.is_empty());
    }

    #[test]
    fn a_missing_file_is_said_with_how_it_comes_to_be() {
        let dir = tempfile::tempdir().unwrap();
        let r = apply_one(Game::Acc, &profile(), None, dir.path(), false);
        let e = r.error.clone().unwrap();
        assert!(
            e.ends_with(
                "が無い（Assetto Corsa Competizione を一度起動して操作設定を保存すると作られる）"
            ),
            "{e}"
        );
        let dir_as_file = Game::Ac.file(dir.path()).unwrap();
        std::fs::create_dir_all(&dir_as_file).unwrap();
        let r = apply_one(Game::Ac, &profile(), None, dir.path(), false);
        let e = r.error.unwrap();
        assert!(e.starts_with(&dir_as_file.display().to_string()), "{e}");
        assert!(!e.contains("一度起動"), "{e}");
        assert!(!r.written);
    }

    #[test]
    fn games_set_by_hand_get_steps() {
        let dir = tempfile::tempdir().unwrap();
        let r = apply_one(Game::Iracing, &profile(), None, dir.path(), false);
        assert_eq!(r.file, None);
        let steps: Vec<(&str, &str)> = r
            .steps
            .iter()
            .map(|s| (s.menu.as_str(), s.press.as_str()))
            .collect();
        assert_eq!(
            steps,
            vec![
                ("Steering", "Wheel の X 軸を動かす"),
                ("Shift Up", "Wheel のボタン 6")
            ]
        );
        for g in [Game::Evo, Game::F1] {
            assert_eq!(
                apply_one(g, &profile(), None, dir.path(), false)
                    .steps
                    .len(),
                2
            );
        }
    }

    #[test]
    fn utf16_files_stay_utf16() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("controls.ini");
        std::fs::write(
            &file,
            bind::encode(AC, bind::Encoding::Utf16Le { bom: true }),
        )
        .unwrap();
        let r = apply_one(Game::Ac, &profile(), Some(file.clone()), dir.path(), false);
        assert!(r.written, "{:?}", r.error);
        let (text, enc) = bind::decode(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(enc, bind::Encoding::Utf16Le { bom: true });
        assert!(text.contains("BUTTON=5"));
    }

    #[test]
    fn import_reads_where_the_game_keeps_its_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = Game::Ac.file(dir.path()).unwrap();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, AC).unwrap();
        let r = import(Game::Ac, None, dir.path(), "mine").unwrap();
        assert_eq!(r.profile.name, "mine");
        assert_eq!(r.profile.buttons[&Action::GearUp].to_string(), "wheel:5");
        let missing = Game::Acc.file(dir.path()).unwrap();
        let e = import(Game::Acc, None, dir.path(), "mine").unwrap_err();
        assert_eq!(
            e.to_string(),
            format!(
                "{} が無い（Assetto Corsa Competizione を一度起動して操作設定を保存すると作られる）",
                missing.display()
            )
        );
        let e = import(Game::Iracing, None, dir.path(), "mine").unwrap_err();
        assert_eq!(e.to_string(), "iRacing の割り当てはファイルから読めない");
    }

    #[test]
    fn acc_is_read_and_written_through_its_adapter() {
        let dir = tempfile::tempdir().unwrap();
        let file = Game::Acc.file(dir.path()).unwrap();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(
            &file,
            r#"{"commandDevices":[{"productName":"Wheel","raceCommandAxisList":[{"axisIndex":0,"axisCode":"Steer"}]}]}"#,
        )
        .unwrap();
        let mut p = import(Game::Acc, None, dir.path(), "acc").unwrap().profile;
        assert_eq!(p.axes[&Axis::Steer].to_string(), "wheel:x");
        set(&mut p, "steer", "wheel:y").unwrap();
        let r = apply_one(Game::Acc, &p, None, dir.path(), true);
        assert_eq!(r.error, None);
        assert_eq!(r.changes.len(), 1);
        std::fs::write(&file, "{").unwrap();
        assert!(import(Game::Acc, None, dir.path(), "acc").is_err());
        let bad = apply_one(Game::Acc, &p, None, dir.path(), true);
        assert!(bad.error.unwrap().starts_with("controls.json: "));
    }

    #[test]
    fn games_say_whether_their_file_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let file = Game::Ac.file(dir.path()).unwrap();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, AC).unwrap();
        let rows: Vec<(Game, &str, bool)> = games(dir.path())
            .into_iter()
            .map(|r| (r.game, r.mode, r.found))
            .collect();
        assert_eq!(
            rows,
            vec![
                (Game::Ac, "write", true),
                (Game::Acc, "write", false),
                (Game::Evo, "guide", false),
                (Game::Iracing, "guide", false),
                (Game::F1, "guide", false),
            ]
        );
    }

    #[test]
    fn groups_hold_every_action_once() {
        let mut all: Vec<Action> = GROUPS.iter().flat_map(|(_, a)| a.iter().copied()).collect();
        all.sort();
        let mut want = Action::ALL.to_vec();
        want.sort();
        assert_eq!(all, want);
        let names: Vec<&str> = GROUPS.iter().map(|(n, _)| *n).collect();
        assert_eq!(
            names,
            vec![
                "シフト",
                "電子制御",
                "車両",
                "ライト・ワイパー",
                "視点",
                "表示"
            ]
        );
    }

    #[test]
    fn games_say_which_actions_they_have() {
        let count = |g: Game| Action::ALL.iter().filter(|a| g.has(**a)).count();
        let counts: Vec<usize> = Game::ALL.into_iter().map(count).collect();
        assert_eq!(counts, vec![18, 29, 22, 23, 14]);
        let axes: Vec<usize> = Game::ALL
            .into_iter()
            .map(|g| Axis::ALL.iter().filter(|a| g.has_axis(**a)).count())
            .collect();
        assert_eq!(axes, vec![5, 5, 5, 5, 4]);
        assert!(!Game::F1.has_axis(Axis::Handbrake));
        assert!(Game::Ac.has(Action::GearUp));
        assert!(!Game::Ac.has(Action::Wipers));
        assert!(Game::Acc.has(Action::Wipers));
        assert!(Game::F1.has(Action::Drs));
    }

    #[test]
    fn every_game_has_a_name_and_a_way() {
        let docs = Path::new("D");
        for g in Game::ALL {
            assert!(!g.title().is_empty());
            assert_eq!(g.file(docs).is_some(), matches!(g, Game::Ac | Game::Acc));
            if g.file(docs).is_none() {
                assert!(g.read("", "x").is_err());
                assert!(g.apply("", &Profile::default()).is_err());
            } else {
                assert!(g.guide(&profile()).0.is_empty());
            }
        }
        assert_eq!(
            serde_json::to_string(&Game::Iracing).unwrap(),
            "\"iracing\""
        );
        let names: Vec<(&str, &str)> = Game::ALL.iter().map(|g| (g.id(), g.title())).collect();
        assert_eq!(
            names,
            vec![
                ("ac", "Assetto Corsa"),
                ("acc", "Assetto Corsa Competizione"),
                ("evo", "Assetto Corsa EVO"),
                ("iracing", "iRacing"),
                ("f1", "F1 25"),
            ]
        );
    }
}
