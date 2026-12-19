//! `vr bind`: one set of button assignments for every game. A profile is
//! kept as JSON under `%LOCALAPPDATA%\vibe-racing\bindings` (`VR_BINDINGS`
//! overrides; the games' files are found under `VR_DOCUMENTS`, else the
//! user's Documents); each game's adapter reads and writes its own controls file,
//! and the games whose files cannot be written get the steps to do by hand.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, bail};
use clap::{Subcommand, ValueEnum};
use serde::Serialize;
use vr_core::bind::{
    self, Action, Axis, AxisInput, Change, Device, GuideStep, Input, Profile, Skipped, Usb,
};

use crate::{EXIT_NOT_FOUND, Format};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize)]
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
    const ALL: [Game; 5] = [Game::Ac, Game::Acc, Game::Evo, Game::Iracing, Game::F1];

    fn id(self) -> &'static str {
        match self {
            Game::Ac => "ac",
            Game::Acc => "acc",
            Game::Evo => "evo",
            Game::Iracing => "iracing",
            Game::F1 => "f1",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Game::Ac => "Assetto Corsa",
            Game::Acc => "Assetto Corsa Competizione",
            Game::Evo => "Assetto Corsa EVO",
            Game::Iracing => "iRacing",
            Game::F1 => "F1 25",
        }
    }

    /// The controls file, for the games whose file is written.
    fn file(self, documents: &Path) -> Option<PathBuf> {
        match self {
            Game::Ac => Some(vr_ac::bindings::controls_path(documents)),
            Game::Acc => Some(vr_acc::bindings::controls_path(documents)),
            _ => None,
        }
    }

    fn guide(self, p: &Profile) -> (Vec<GuideStep>, Vec<Skipped>) {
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

    fn read(self, text: &str, name: &str) -> anyhow::Result<bind::Read> {
        Ok(match self {
            Game::Ac => vr_ac::bindings::read(text, name),
            Game::Acc => vr_acc::bindings::read(text, name).map_err(anyhow::Error::msg)?,
            _ => bail!("{} の割り当てはファイルから読めない", self.title()),
        })
    }

    fn apply(self, text: &str, p: &Profile) -> anyhow::Result<bind::Applied> {
        Ok(match self {
            Game::Ac => vr_ac::bindings::apply(text, p),
            Game::Acc => vr_acc::bindings::apply(text, p).map_err(anyhow::Error::msg)?,
            _ => bail!("{} の割り当てはファイルに書けない", self.title()),
        })
    }
}

#[derive(Debug, Subcommand)]
pub enum BindCmd {
    /// The profiles kept.
    List,
    /// A profile: its devices and what each button does.
    Show {
        #[arg(long, default_value = "default")]
        profile: String,
    },
    /// The games, where their controls are kept and whether `apply` writes
    /// them or gives steps to follow.
    Games,
    /// Make a profile from a game already set up (`--force` replaces one).
    Import {
        /// The game to read (the global `--game` is the telemetry source's).
        #[arg(value_name = "GAME")]
        from: Game,
        #[arg(long, default_value = "default")]
        profile: String,
        /// The game's controls file (default: where the game keeps it).
        #[arg(long)]
        file: Option<PathBuf>,
        #[arg(long)]
        force: bool,
    },
    /// Bind an action (`gear_up`, `tc_up`... see `vr bind show`) to an
    /// input (`wheel:6`, `wheel:hat1:up`, `key:Ctrl+T`), or an axis
    /// (`steer`, `throttle`...) to one (`pedals:z`).
    Set {
        what: String,
        input: String,
        #[arg(long, default_value = "default")]
        profile: String,
    },
    /// Leave an action or axis unbound.
    Unset {
        what: String,
        #[arg(long, default_value = "default")]
        profile: String,
    },
    /// Add a device to a profile, or rename or re-identify one.
    Device {
        /// The short name inputs use (`wheel` in `wheel:6`).
        id: String,
        /// The product name Windows shows.
        #[arg(long)]
        name: String,
        /// The USB VID:PID in hex (`16D0:0D60`), for games that never saw
        /// the device.
        #[arg(long)]
        usb: Option<String>,
        #[arg(long, default_value = "default")]
        profile: String,
    },
    /// Write the profile into the games (default: every game whose file is
    /// found), keeping a copy of each file first; games set by hand get the
    /// steps.
    Apply {
        games: Vec<Game>,
        #[arg(long, default_value = "default")]
        profile: String,
        /// The controls file (one game only).
        #[arg(long)]
        file: Option<PathBuf>,
        /// Say what would change; write nothing.
        #[arg(long)]
        dry_run: bool,
    },
}

/// Where profiles are kept.
pub fn store() -> PathBuf {
    std::env::var_os("VR_BINDINGS").map_or_else(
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
fn documents() -> PathBuf {
    std::env::var_os("VR_DOCUMENTS")
        .map(PathBuf::from)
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

fn names(store: &Path) -> Vec<String> {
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

/// One game's answer to `apply`.
#[derive(Debug, Serialize)]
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
        let bytes = std::fs::read(&path).with_context(|| {
            format!(
                "{} が無い（{} を一度起動して操作設定を保存すると作られる）",
                path.display(),
                game.title()
            )
        })?;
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
    if let Some(a) = Action::from_id(what) {
        let i: Input = input.parse().map_err(anyhow::Error::msg)?;
        p.buttons.insert(a, i);
    } else if let Some(a) = Axis::from_id(what) {
        let i: AxisInput = input.parse().map_err(anyhow::Error::msg)?;
        p.axes.insert(a, i);
    } else {
        bail!("`{what}` は操作の名前ではない（vr bind show で一覧）");
    }
    Ok(())
}

pub fn unset(p: &mut Profile, what: &str) -> anyhow::Result<bool> {
    if let Some(a) = Action::from_id(what) {
        Ok(p.buttons.remove(&a).is_some())
    } else if let Some(a) = Axis::from_id(what) {
        Ok(p.axes.remove(&a).is_some())
    } else {
        bail!("`{what}` は操作の名前ではない（vr bind show で一覧）")
    }
}

/// A profile as the driver reads it.
pub fn render(p: &Profile) -> String {
    let mut out = format!("プロファイル {}\n", p.name);
    if p.devices.is_empty() {
        out.push_str("デバイス: なし（vr bind import か vr bind device で追加）\n");
    }
    for d in &p.devices {
        let usb = d.usb.map(|u| format!(" [{u}]")).unwrap_or_default();
        out.push_str(&format!("デバイス {}: {}{usb}\n", d.id, d.name));
    }
    for a in Axis::ALL {
        let v = p.axes.get(&a).map_or("-".to_string(), |i| i.to_string());
        out.push_str(&format!("  {:<16} {:<14} {}\n", a.id(), v, a.label()));
    }
    for a in Action::ALL {
        let v = p.buttons.get(&a).map_or("-".to_string(), |i| i.to_string());
        out.push_str(&format!("  {:<16} {:<14} {}\n", a.id(), v, a.label()));
    }
    for q in p.problems() {
        out.push_str(&format!("注意 {}: {}\n", q.what, q.why));
    }
    out
}

fn render_result(r: &GameResult, dry_run: bool) -> String {
    let mut out = r.game.title().to_string();
    if let Some(e) = &r.error {
        out.push_str(&format!(": できない。{e}\n"));
        return out;
    }
    if r.file.is_none() {
        out.push_str(": ゲームの操作設定で次のとおり割り当てる\n");
        for s in &r.steps {
            out.push_str(&format!("  {} → {}\n", s.menu, s.press));
        }
    } else if r.changes.is_empty() {
        out.push_str(": 変更なし\n");
    } else {
        let verb = if dry_run {
            "書き換える予定"
        } else {
            "書き換えた"
        };
        out.push_str(&format!(": {} 件{verb}\n", r.changes.len()));
        for c in &r.changes {
            let from = c.from.as_deref().unwrap_or("なし");
            let to = c.to.as_deref().unwrap_or("なし");
            out.push_str(&format!("  {} {from} → {to}\n", c.what));
        }
        if let Some(b) = &r.backup {
            out.push_str(&format!("  元のファイル: {}\n", b.display()));
        }
        if r.written {
            out.push_str("  ゲームを開いていたら再起動で反映\n");
        }
    }
    for s in &r.skipped {
        out.push_str(&format!("  除外 {}: {}\n", s.what, s.why));
    }
    out
}

#[derive(Serialize)]
struct GameRow {
    game: Game,
    title: &'static str,
    /// `write`: `apply` writes the file; `guide`: steps by hand.
    mode: &'static str,
    file: Option<PathBuf>,
    found: bool,
}

pub fn run(cmd: BindCmd, fmt: Format) -> anyhow::Result<ExitCode> {
    let store = store();
    let docs = documents();
    let need = |name: &str| -> anyhow::Result<Profile> {
        load(&store, name)?.with_context(|| {
            format!("プロファイル {name} が無い（vr bind import か vr bind set で作る）")
        })
    };
    let fresh = |name: &str| -> anyhow::Result<Profile> {
        Ok(load(&store, name)?.unwrap_or_else(|| Profile {
            name: name.to_string(),
            ..Default::default()
        }))
    };
    let show = |p: &Profile| -> anyhow::Result<()> {
        match fmt {
            Format::Json => crate::out::json(p),
            Format::Text => {
                print!("{}", render(p));
                Ok(())
            }
        }
    };
    match cmd {
        BindCmd::List => {
            let list = names(&store);
            match fmt {
                Format::Json => crate::out::json(&list)?,
                Format::Text if list.is_empty() => println!("プロファイルなし"),
                Format::Text => println!("{}", list.join("\n")),
            }
        }
        BindCmd::Show { profile } => match load(&store, &profile)? {
            Some(p) => show(&p)?,
            None => {
                eprintln!("プロファイル {profile} が無い");
                return Ok(ExitCode::from(EXIT_NOT_FOUND));
            }
        },
        BindCmd::Games => {
            let rows: Vec<GameRow> = Game::ALL
                .into_iter()
                .map(|g| {
                    let file = g.file(&docs);
                    GameRow {
                        game: g,
                        title: g.title(),
                        mode: if file.is_some() { "write" } else { "guide" },
                        found: file.as_deref().is_some_and(Path::exists),
                        file,
                    }
                })
                .collect();
            match fmt {
                Format::Json => crate::out::json(&rows)?,
                Format::Text => {
                    for r in rows {
                        let how = match (&r.file, r.found) {
                            (Some(f), true) => format!("書き換え {}", f.display()),
                            (Some(f), false) => format!("書き換え（未作成 {}）", f.display()),
                            (None, _) => "手順を表示".to_string(),
                        };
                        println!("{:<8} {:<28} {how}", r.game.id(), r.title);
                    }
                }
            }
        }
        BindCmd::Import {
            from: game,
            profile,
            file,
            force,
        } => {
            if !force && load(&store, &profile)?.is_some() {
                bail!("プロファイル {profile} はもうある（--force で置き換え、--profile で別名）");
            }
            let path = file
                .or_else(|| game.file(&docs))
                .with_context(|| format!("{} の割り当てはファイルから読めない", game.title()))?;
            let bytes = std::fs::read(&path).with_context(|| path.display().to_string())?;
            let (text, _) = bind::decode(&bytes).map_err(anyhow::Error::msg)?;
            let r = game.read(&text, &profile)?;
            save(&store, &r.profile)?;
            match fmt {
                Format::Json => crate::out::json(&serde_json::json!({
                    "profile": r.profile,
                    "skipped": r.skipped,
                }))?,
                Format::Text => {
                    print!("{}", render(&r.profile));
                    for s in &r.skipped {
                        println!("除外 {}: {}", s.what, s.why);
                    }
                }
            }
        }
        BindCmd::Set {
            what,
            input,
            profile,
        } => {
            let mut p = fresh(&profile)?;
            set(&mut p, &what, &input)?;
            save(&store, &p)?;
            show(&p)?;
        }
        BindCmd::Unset { what, profile } => {
            let mut p = need(&profile)?;
            unset(&mut p, &what)?;
            save(&store, &p)?;
            show(&p)?;
        }
        BindCmd::Device {
            id,
            name,
            usb,
            profile,
        } => {
            if !bind::valid_id(&id) {
                bail!("デバイス ID `{id}` は英数字・- ・_ だけで");
            }
            let usb: Option<Usb> = usb
                .map(|u| u.parse())
                .transpose()
                .map_err(anyhow::Error::msg)?;
            let mut p = fresh(&profile)?;
            match p.devices.iter_mut().find(|d| d.id == id) {
                Some(d) => {
                    d.name = name;
                    if usb.is_some() {
                        d.usb = usb;
                    }
                }
                None => p.devices.push(Device {
                    id,
                    name,
                    usb,
                    instance: None,
                }),
            }
            save(&store, &p)?;
            show(&p)?;
        }
        BindCmd::Apply {
            games,
            profile,
            file,
            dry_run,
        } => {
            let p = need(&profile)?;
            if file.is_some() && games.len() != 1 {
                bail!("--file はゲームを 1 つだけ指定したとき");
            }
            let games = if games.is_empty() {
                Game::ALL.to_vec()
            } else {
                games
            };
            let results: Vec<GameResult> = games
                .into_iter()
                .map(|g| apply_one(g, &p, file.clone(), &docs, dry_run))
                .collect();
            match fmt {
                Format::Json => crate::out::json(&results)?,
                Format::Text => {
                    for q in p.problems() {
                        println!("注意 {}: {}", q.what, q.why);
                    }
                    for r in &results {
                        print!("{}", render_result(r, dry_run));
                    }
                }
            }
        }
    }
    Ok(ExitCode::SUCCESS)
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
        let p = profile();
        let path = save(dir.path(), &p).unwrap();
        assert_eq!(path, dir.path().join("gt3.json"));
        assert_eq!(load(dir.path(), "gt3").unwrap(), Some(p));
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
    fn apply_keeps_the_old_file_and_writes_the_new_one() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("controls.ini");
        std::fs::write(&file, AC).unwrap();
        let p = profile();

        let dry = apply_one(Game::Ac, &p, Some(file.clone()), dir.path(), true);
        assert_eq!(dry.error, None);
        assert_eq!(dry.changes.len(), 2);
        assert!(!dry.written);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), AC);
        assert!(render_result(&dry, true).contains(": 2 件書き換える予定\n"));

        let r = apply_one(Game::Ac, &p, Some(file.clone()), dir.path(), false);
        assert!(r.written);
        let backup = r.backup.clone().unwrap();
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), AC);
        let now = std::fs::read_to_string(&file).unwrap();
        assert!(now.contains("[GEARUP]\nJOY=0\nBUTTON=5\n"), "{now}");
        let text = render_result(&r, false);
        assert!(text.contains("  gear_up wheel:5 → wheel:6\n"), "{text}");
        assert!(text.contains("ゲームを開いていたら再起動で反映"));

        let again = apply_one(Game::Ac, &p, Some(file.clone()), dir.path(), false);
        assert!(!again.written);
        assert_eq!(again.backup, None);
        assert_eq!(render_result(&again, false), "Assetto Corsa: 変更なし\n");
    }

    #[test]
    fn a_missing_file_is_said_with_how_it_comes_to_be() {
        let dir = tempfile::tempdir().unwrap();
        let r = apply_one(Game::Acc, &profile(), None, dir.path(), false);
        let e = r.error.clone().unwrap();
        assert!(
            e.contains("Assetto Corsa Competizione を一度起動して操作設定を保存すると作られる"),
            "{e}"
        );
        assert!(render_result(&r, false).starts_with("Assetto Corsa Competizione: できない。"));
    }

    #[test]
    fn games_set_by_hand_get_steps() {
        let dir = tempfile::tempdir().unwrap();
        let r = apply_one(Game::Iracing, &profile(), None, dir.path(), false);
        assert_eq!(r.file, None);
        let text = render_result(&r, false);
        assert_eq!(
            text,
            "iRacing: ゲームの操作設定で次のとおり割り当てる\n  Steering → Wheel の X 軸を動かす\n  Shift Up → Wheel のボタン 6\n"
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
    fn a_profile_reads_as_a_table() {
        let text = render(&profile());
        assert!(
            text.starts_with("プロファイル gt3\nデバイス wheel: Wheel\n"),
            "{text}"
        );
        assert!(
            text.contains("  gear_up          wheel:6        シフトアップ\n"),
            "{text}"
        );
        assert!(text.contains("  brake            -              ブレーキ\n"));
        let empty = render(&Profile {
            name: "x".into(),
            ..Default::default()
        });
        assert!(empty.contains("デバイス: なし"));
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
