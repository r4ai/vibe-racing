//! `vr control`: telling the game what the engineer decided — the pit crew's
//! list, chat, the game's recording and the in-car settings — under the
//! capabilities in `control.json`.

use std::process::ExitCode;
use std::time::Duration;

use clap::{Args, Subcommand};
use vr_core::{Command, Corner};
use vr_server::control::{
    Control, ControlReport, ControlRequest, ControlStatus, Policy, SetupList,
};

use crate::Format;
use crate::client::{self, HttpClient};
use crate::sources::SourceArgs;

/// Whether the driver agreed, and whether to do it at all.
#[derive(Debug, Clone, Copy, Args)]
pub struct Ask {
    /// The driver said yes (for capabilities set to `ask`).
    #[arg(long)]
    pub yes: bool,
    /// Say what would be done; do nothing.
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, Subcommand)]
pub enum ControlCmd {
    /// What may be done (control.json) and what the game can do.
    Status,
    /// The pit crew's list for the next stop.
    Pit {
        #[command(subcommand)]
        cmd: PitCmd,
    },
    /// A line in the game's chat (`#fuel 30` style commands too).
    Chat {
        #[arg(required = true)]
        text: Vec<String>,
        #[command(flatten)]
        ask: Ask,
    },
    /// One of the driver's chat macros (iRacing: 1-15).
    Macro {
        number: u8,
        #[command(flatten)]
        ask: Ask,
    },
    /// Bring an in-car setting (`brake_bias`, `traction_control`, `abs`...,
    /// ids as `vr car` shows them) to a value, with the driver's key bindings
    /// in control.json. Needs `vr serve`, which watches the value move.
    Adjust {
        id: String,
        value: f64,
        #[command(flatten)]
        ask: Ask,
    },
    /// Start (or with `--off` stop) the game's own telemetry recording.
    Record {
        #[arg(long)]
        off: bool,
        #[command(flatten)]
        ask: Ask,
    },
    /// The car's setup files: what there is, and putting new ones there for
    /// the garage to offer.
    Setup {
        #[command(subcommand)]
        cmd: SetupCmd,
    },
}

#[derive(Debug, Subcommand)]
pub enum SetupCmd {
    /// The setups of the car being driven, and the one loaded.
    List,
    /// Put a setup file among the car's setups (never over one there). The
    /// driver loads it in the garage.
    Install {
        /// The setup file.
        #[arg(value_name = "FILE")]
        setup: String,
        /// Its name among the car's setups (`sprint.sto`, `vr/sprint.sto`);
        /// the file's own by default.
        #[arg(long)]
        name: Option<String>,
        #[command(flatten)]
        ask: Ask,
    },
}

#[derive(Debug, Subcommand)]
pub enum PitCmd {
    /// Fuel to add at the stop, litres (none: the amount already set).
    Fuel {
        litres: Option<f64>,
        /// What it takes to the finish at the pace of the laps so far, and
        /// half a lap more (`add_with_margin_l` of `vr fuel`).
        #[arg(long, conflicts_with = "litres")]
        to_finish: bool,
        #[command(flatten)]
        ask: Ask,
    },
    /// No fuel at the stop.
    NoFuel {
        #[command(flatten)]
        ask: Ask,
    },
    /// Change tyres at the stop: `all`, `front`, `rear`, `left`, `right` or
    /// corners `lf,rf,lr,rr`; optionally at a cold pressure.
    Tyres {
        #[arg(default_value = "all", value_delimiter = ',')]
        corners: Vec<String>,
        /// Cold pressure, kPa.
        #[arg(long)]
        kpa: Option<f64>,
        #[command(flatten)]
        ask: Ask,
    },
    /// Change no tyres at the stop.
    NoTyres {
        #[command(flatten)]
        ask: Ask,
    },
    /// The compound of the next set (iRacing: its number, 0 first).
    Compound {
        compound: String,
        #[command(flatten)]
        ask: Ask,
    },
    /// A fast repair at the stop (`--off`: not).
    Repair {
        #[arg(long)]
        off: bool,
        #[command(flatten)]
        ask: Ask,
    },
    /// Tear off / clean the windscreen at the stop (`--off`: not).
    Tearoff {
        #[arg(long)]
        off: bool,
        #[command(flatten)]
        ask: Ask,
    },
    /// Forget everything asked of the pit crew.
    Clear {
        #[command(flatten)]
        ask: Ask,
    },
}

/// Corners by name: `lf`, or a pair or all of them.
pub fn corners(names: &[String]) -> anyhow::Result<Vec<Corner>> {
    let mut out = Vec::new();
    for n in names {
        let some: &[Corner] = match n.trim().to_lowercase().as_str() {
            "all" | "four" => &Corner::ALL,
            "front" | "fronts" => &[Corner::Lf, Corner::Rf],
            "rear" | "rears" => &[Corner::Lr, Corner::Rr],
            "left" | "lefts" => &[Corner::Lf, Corner::Lr],
            "right" | "rights" => &[Corner::Rf, Corner::Rr],
            "lf" => &[Corner::Lf],
            "rf" => &[Corner::Rf],
            "lr" => &[Corner::Lr],
            "rr" => &[Corner::Rr],
            other => anyhow::bail!(
                "unknown tyre `{other}`: all, front, rear, left, right, lf, rf, lr, rr"
            ),
        };
        for c in some {
            if !out.contains(c) {
                out.push(*c);
            }
        }
    }
    Ok(out)
}

/// The request a command makes; none for `status` and `setup list`.
pub fn request(cmd: ControlCmd) -> anyhow::Result<Option<ControlRequest>> {
    let (command, ask) = match cmd {
        ControlCmd::Status
        | ControlCmd::Setup {
            cmd: SetupCmd::List,
        } => return Ok(None),
        ControlCmd::Setup {
            cmd: SetupCmd::Install { setup, name, ask },
        } => {
            // The server may run elsewhere in the folder tree: send it the
            // whole path.
            let from = std::path::absolute(&setup)
                .map(|p| p.display().to_string())
                .unwrap_or(setup);
            (Command::SetupInstall { from, name }, ask)
        }
        ControlCmd::Chat { text, ask } => (
            Command::Chat {
                text: text.join(" "),
            },
            ask,
        ),
        ControlCmd::Macro { number, ask } => (Command::ChatMacro { number }, ask),
        ControlCmd::Adjust { id, value, ask } => (Command::Adjust { id, value }, ask),
        ControlCmd::Record { off, ask } => (Command::Record { on: !off }, ask),
        ControlCmd::Pit { cmd } => match cmd {
            PitCmd::Fuel { litres, ask, .. } => (Command::PitFuel { litres }, ask),
            PitCmd::NoFuel { ask } => (Command::PitNoFuel, ask),
            PitCmd::Tyres {
                corners: names,
                kpa,
                ask,
            } => (
                Command::PitTyres {
                    corners: corners(&names)?,
                    kpa,
                },
                ask,
            ),
            PitCmd::NoTyres { ask } => (Command::PitNoTyres, ask),
            PitCmd::Compound { compound, ask } => (Command::PitCompound { compound }, ask),
            PitCmd::Repair { off, ask } => (Command::PitFastRepair { on: !off }, ask),
            PitCmd::Tearoff { off, ask } => (Command::PitTearoff { on: !off }, ask),
            PitCmd::Clear { ask } => (Command::PitClear, ask),
        },
    };
    Ok(Some(ControlRequest {
        command,
        confirmed: ask.yes,
        dry_run: ask.dry_run,
    }))
}

/// The litres `pit fuel --to-finish` asks for: to the finish and half a lap.
pub fn litres_to_finish(fuel: &vr_engine::FuelReport) -> anyhow::Result<f64> {
    let f = fuel
        .fuel
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("the game shows no fuel"))?;
    f.add_with_margin_l.ok_or_else(|| {
        anyhow::anyhow!(
            "no fuel to the finish known yet: it takes the use of a lap and the laps or time left (`vr serve` keeps them)"
        )
    })
}

/// `pit fuel --to-finish` with its litres worked out, by `fuel`.
fn with_fuel_to_finish(
    cmd: ControlCmd,
    fuel: impl FnOnce() -> anyhow::Result<vr_engine::FuelReport>,
) -> anyhow::Result<ControlCmd> {
    Ok(match cmd {
        ControlCmd::Pit {
            cmd:
                PitCmd::Fuel {
                    to_finish: true,
                    ask,
                    ..
                },
        } => ControlCmd::Pit {
            cmd: PitCmd::Fuel {
                litres: Some(litres_to_finish(&fuel()?)?),
                to_finish: false,
                ask,
            },
        },
        other => other,
    })
}

/// Settings move key by key: a call may take a few seconds.
const CONTROL_TIMEOUT: Duration = Duration::from_secs(30);

pub fn run(
    cmd: ControlCmd,
    src: &SourceArgs,
    server: Option<&str>,
    fmt: Format,
) -> anyhow::Result<ExitCode> {
    let listing = matches!(
        cmd,
        ControlCmd::Setup {
            cmd: SetupCmd::List
        }
    );
    let setups = matches!(cmd, ControlCmd::Setup { .. });
    let cmd = with_fuel_to_finish(cmd, || {
        let backend = client::resolve(src, server)?;
        backend.api().fuel().map_err(|e| anyhow::anyhow!("{e}"))
    })?;
    let req = request(cmd)?;
    // A running server tells the game it reads; `--game` asks it here.
    let http = (!src.explicit())
        .then(|| client::find_server(server))
        .flatten()
        .map(|c| HttpClient::new(c.base().to_string(), Some(CONTROL_TIMEOUT)));
    let here = || -> anyhow::Result<Control> {
        let path = vr_server::control::policy_path();
        Ok(Control::new(Policy::load(&path)?, src.controller(), None)
            .shared(vr_server::control::history_path(&path))
            .logged(vr_server::control::log_path(&path)))
    };
    // Where the car's setups are comes from the game's own session info.
    let info = || {
        setups
            .then(|| client::load_local(src).ok())
            .flatten()
            .and_then(|st| st.extras().and_then(|e| e.info.clone()))
    };
    if listing {
        let list = match &http {
            Some(c) => c.control_setups()?,
            None => here()?
                .setups(info().as_ref())
                .map_err(|e| anyhow::anyhow!("{e}"))?,
        };
        print(fmt, &list, setups_text(&list))?;
        return Ok(ExitCode::SUCCESS);
    }
    match req {
        None => {
            let status = match &http {
                Some(c) => c.control_status()?,
                None => here()?.status(),
            };
            print(fmt, &status, status_text(&status))?;
        }
        Some(req) => {
            let report = match &http {
                Some(c) => c.control(&req)?,
                None => here()?
                    .run(&req, &|_| None, info().as_ref())
                    .map_err(|e| anyhow::anyhow!("{e}"))?,
            };
            print(fmt, &report, report_text(&report))?;
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn print<T: serde::Serialize>(fmt: Format, v: &T, text: String) -> anyhow::Result<()> {
    match fmt {
        Format::Json => crate::out::json(v),
        Format::Text => {
            println!("{text}");
            Ok(())
        }
    }
}

pub fn setups_text(l: &SetupList) -> String {
    let mut out = format!("{} setups in {}", l.game, l.dir);
    if let Some(n) = &l.loaded {
        out.push_str(&format!("\nloaded: {n}"));
    }
    if l.files.is_empty() {
        out.push_str("\n(none)");
    }
    for f in &l.files {
        out.push_str(&format!("\n  {} ({} bytes)", f.name, f.bytes));
    }
    out
}

pub fn report_text(r: &ControlReport) -> String {
    if r.done {
        format!("done: {}", r.detail)
    } else {
        r.detail.clone()
    }
}

pub fn status_text(s: &ControlStatus) -> String {
    let mut out = format!(
        "game: {}\ncan: {}\n",
        s.game.as_deref().unwrap_or("none that takes commands"),
        if s.can.is_empty() {
            "nothing".to_string()
        } else {
            s.can.join(", ")
        }
    );
    let p = &s.policy;
    out.push_str(&format!(
        "policy: default {:?}{}, at most {} a minute\n",
        p.default,
        if p.bypass { ", bypass (all auto)" } else { "" },
        p.per_minute
    ));
    for (cap, g) in &p.grants {
        out.push_str(&format!("  {cap}: {:?}", g.mode));
        match (g.min, g.max) {
            (None, None) => {}
            (min, max) => out.push_str(&format!(
                " ({}..{})",
                min.map(|v| v.to_string()).unwrap_or_default(),
                max.map(|v| v.to_string()).unwrap_or_default()
            )),
        }
        out.push('\n');
    }
    for (id, b) in &p.keys {
        out.push_str(&format!("  keys {id}: up {} / down {}\n", b.up, b.down));
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(n: &[&str]) -> Vec<String> {
        n.iter().map(|s| s.to_string()).collect()
    }

    fn fuel_report(add: Option<f64>) -> vr_engine::FuelReport {
        vr_engine::FuelReport {
            meta: vr_engine::Meta {
                game: "synthetic".into(),
                source: vr_engine::SourceKind::Live,
                connected: true,
                age_ms: None,
                history: true,
                session_time_s: None,
                capabilities: vr_core::Capabilities::ALL,
            },
            fuel: add.map(|a| vr_engine::FuelInfo {
                fuel_l: None,
                capacity_l: None,
                per_lap_l: None,
                basis: vr_engine::FuelBasis::History,
                laps_sampled: 3,
                laps_of_fuel: None,
                laps_to_finish: None,
                to_finish_l: None,
                add_with_margin_l: Some(a),
                last_lap_on_fuel: None,
                stops_needed: None,
                save_target_l: None,
            }),
        }
    }

    fn fuel_cmd(litres: Option<f64>, to_finish: bool) -> ControlCmd {
        ControlCmd::Pit {
            cmd: PitCmd::Fuel {
                litres,
                to_finish,
                ask: Ask {
                    yes: false,
                    dry_run: true,
                },
            },
        }
    }

    #[test]
    fn fuel_to_the_finish_is_worked_out_before_it_is_asked_for() {
        let req = request(
            with_fuel_to_finish(fuel_cmd(None, true), || Ok(fuel_report(Some(23.5)))).unwrap(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(req.command, Command::PitFuel { litres: Some(23.5) });
        assert!(req.dry_run);
        // Litres given: the fuel is not looked at.
        let req = request(
            with_fuel_to_finish(fuel_cmd(Some(10.0), false), || panic!("not looked at")).unwrap(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(req.command, Command::PitFuel { litres: Some(10.0) });
        // Not known yet, or no fuel at all: said, nothing asked.
        let e = with_fuel_to_finish(fuel_cmd(None, true), || Ok(fuel_report(None)))
            .unwrap_err()
            .to_string();
        assert_eq!(e, "the game shows no fuel");
        let mut r = fuel_report(Some(1.0));
        r.fuel.as_mut().unwrap().add_with_margin_l = None;
        let e = litres_to_finish(&r).unwrap_err().to_string();
        assert!(e.starts_with("no fuel to the finish known yet"), "{e}");
        assert!(with_fuel_to_finish(fuel_cmd(None, true), || anyhow::bail!("no server")).is_err());
    }

    #[test]
    fn tyres_are_named_as_a_driver_says_them() {
        use Corner::*;
        assert_eq!(corners(&names(&["all"])).unwrap(), [Lf, Rf, Lr, Rr]);
        assert_eq!(corners(&names(&["front"])).unwrap(), [Lf, Rf]);
        assert_eq!(corners(&names(&["Rears"])).unwrap(), [Lr, Rr]);
        assert_eq!(corners(&names(&["left"])).unwrap(), [Lf, Lr]);
        assert_eq!(corners(&names(&["right"])).unwrap(), [Rf, Rr]);
        assert_eq!(corners(&names(&["rr", " lf ", "rr"])).unwrap(), [Rr, Lf]);
        assert_eq!(corners(&names(&["front", "left"])).unwrap(), [Lf, Rf, Lr]);
        let e = corners(&names(&["middle"])).unwrap_err().to_string();
        assert!(e.starts_with("unknown tyre `middle`"), "{e}");
    }

    #[test]
    fn commands_become_requests() {
        let ask = |yes, dry_run| Ask { yes, dry_run };
        let r = request(ControlCmd::Pit {
            cmd: PitCmd::Fuel {
                litres: Some(30.0),
                to_finish: false,
                ask: ask(true, false),
            },
        })
        .unwrap()
        .unwrap();
        assert_eq!(
            r,
            ControlRequest {
                command: Command::PitFuel { litres: Some(30.0) },
                confirmed: true,
                dry_run: false
            }
        );
        let r = request(ControlCmd::Chat {
            text: names(&["box", "this", "lap"]),
            ask: ask(false, true),
        })
        .unwrap()
        .unwrap();
        assert_eq!(
            (r.command, r.dry_run),
            (
                Command::Chat {
                    text: "box this lap".into()
                },
                true
            )
        );
        let off = |c| request(c).unwrap().unwrap().command;
        assert_eq!(
            off(ControlCmd::Record {
                off: true,
                ask: ask(false, false)
            }),
            Command::Record { on: false }
        );
        assert_eq!(
            off(ControlCmd::Pit {
                cmd: PitCmd::Repair {
                    off: false,
                    ask: ask(false, false)
                }
            }),
            Command::PitFastRepair { on: true }
        );
        assert_eq!(
            off(ControlCmd::Pit {
                cmd: PitCmd::Tearoff {
                    off: true,
                    ask: ask(false, false)
                }
            }),
            Command::PitTearoff { on: false }
        );
        assert!(request(ControlCmd::Status).unwrap().is_none());
    }

    #[test]
    fn status_and_reports_read_in_a_line_or_two() {
        let s = Control::new(
            Policy::default(),
            Some(Box::new(vr_replay::SynthController::default())),
            None,
        )
        .status();
        let t = status_text(&s);
        assert!(
            t.starts_with("game: synthetic\ncan: pit.fuel, pit.tyres"),
            "{t}"
        );
        assert!(
            t.contains("policy: default Ask, at most 30 a minute"),
            "{t}"
        );
        assert!(t.contains("  pit.*: Auto\n"), "{t}");
        assert!(t.contains("  chat: Ask"), "{t}");
        let none = status_text(&Control::default().status());
        assert!(
            none.starts_with("game: none that takes commands\ncan: nothing"),
            "{none}"
        );
        let r = |done| ControlReport {
            capability: "pit.fuel".into(),
            done,
            detail: "fuel 30 L at the stop".into(),
            from: None,
            to: None,
        };
        assert_eq!(report_text(&r(true)), "done: fuel 30 L at the stop");
        assert_eq!(report_text(&r(false)), "fuel 30 L at the stop");
    }
}
