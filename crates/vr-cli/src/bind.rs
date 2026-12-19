//! `vr bind`: one set of button assignments for every game. A profile is
//! kept as JSON under `%LOCALAPPDATA%\vibe-racing\bindings` (`VR_BINDINGS`
//! overrides; the games' files are found under `VR_DOCUMENTS`, else the
//! user's Documents); each game's adapter reads and writes its own controls file,
//! and the games whose files cannot be written get the steps to do by hand.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, bail};
use clap::Subcommand;
use vr_bind::{
    Game, GameResult, apply_one, documents, games, import, load, load_or_new, names, save, set,
    set_device, store, unset,
};
use vr_core::bind::{Action, Axis, Profile};

use crate::{EXIT_NOT_FOUND, Format};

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

pub fn run(cmd: BindCmd, fmt: Format) -> anyhow::Result<ExitCode> {
    let store = store();
    let docs = documents();
    let need = |name: &str| -> anyhow::Result<Profile> {
        load(&store, name)?.with_context(|| {
            format!("プロファイル {name} が無い（vr bind import か vr bind set で作る）")
        })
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
            let rows = games(&docs);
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
            let r = import(game, file, &docs, &profile)?;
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
            let mut p = load_or_new(&store, &profile)?;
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
            let mut p = load_or_new(&store, &profile)?;
            set_device(&mut p, &id, &name, usb.as_deref())?;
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
    use std::path::Path;

    use vr_core::bind::Device;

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
    fn results_read_as_what_changed() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("controls.ini");
        std::fs::write(&file, AC).unwrap();
        let p = profile();
        let dry = apply_one(Game::Ac, &p, Some(file.clone()), dir.path(), true);
        assert!(render_result(&dry, true).contains(": 2 件書き換える予定\n"));
        let r = apply_one(Game::Ac, &p, Some(file.clone()), dir.path(), false);
        let text = render_result(&r, false);
        assert!(text.contains(": 2 件書き換えた\n"), "{text}");
        assert!(text.contains("  gear_up wheel:5 → wheel:6\n"), "{text}");
        assert!(text.contains("  元のファイル: "), "{text}");
        assert!(text.contains("ゲームを開いていたら再起動で反映"));
        let again = apply_one(Game::Ac, &p, Some(file), dir.path(), false);
        assert_eq!(render_result(&again, false), "Assetto Corsa: 変更なし\n");
        let missing = apply_one(Game::Acc, &p, None, dir.path(), false);
        assert!(
            render_result(&missing, false).starts_with("Assetto Corsa Competizione: できない。")
        );
        let by_hand = apply_one(Game::Iracing, &p, None, Path::new("D"), false);
        assert_eq!(
            render_result(&by_hand, false),
            "iRacing: ゲームの操作設定で次のとおり割り当てる\n  Steering → Wheel の X 軸を動かす\n  Shift Up → Wheel のボタン 6\n"
        );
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
}
