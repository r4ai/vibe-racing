//! Talking back to the game: the commands an engineer gives the car and the
//! pit crew, in the same words for every game. Each game's adapter turns
//! them into what that game understands, or says it cannot.

use serde::{Deserialize, Serialize};

/// A tyre corner, for the commands that name some.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Corner {
    Lf,
    Rf,
    Lr,
    Rr,
}

impl Corner {
    pub const ALL: [Corner; 4] = [Corner::Lf, Corner::Rf, Corner::Lr, Corner::Rr];

    pub fn as_str(self) -> &'static str {
        match self {
            Corner::Lf => "lf",
            Corner::Rf => "rf",
            Corner::Lr => "lr",
            Corner::Rr => "rr",
        }
    }
}

/// One thing to tell the game.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case")]
pub enum Command {
    /// Fuel to add at the next stop, litres (`None`: keep what is set).
    PitFuel { litres: Option<f64> },
    /// No fuel at the next stop.
    PitNoFuel,
    /// Change these tyres at the next stop, at these cold pressures (kPa;
    /// `None`: keep the pressure set).
    PitTyres {
        corners: Vec<Corner>,
        #[serde(default)]
        kpa: Option<f64>,
    },
    /// Change no tyres at the next stop.
    PitNoTyres,
    /// The compound for the next set (the game's own index or name).
    PitCompound { compound: String },
    /// Use a fast repair at the next stop (or not).
    PitFastRepair { on: bool },
    /// Tear off the visor strip / clean the windscreen at the next stop.
    PitTearoff { on: bool },
    /// Forget everything asked of the pit crew.
    PitClear,
    /// A line in the game's text chat (`#fuel 30` style commands included).
    Chat { text: String },
    /// One of the driver's chat macros, by number.
    ChatMacro { number: u8 },
    /// Bring an in-car setting to this value (`brake_bias`,
    /// `traction_control`...), on the scale the game shows it.
    Adjust { id: String, value: f64 },
    /// Start or stop the game's own telemetry recording.
    Record { on: bool },
    /// Put a setup file among the car's setups, so the game offers it in the
    /// garage (`name`: the file name there; the source's by default).
    SetupInstall {
        from: String,
        #[serde(default)]
        name: Option<String>,
    },
}

impl Command {
    /// The capability a command needs: `pit.fuel`, `adjust.brake_bias`...
    pub fn capability(&self) -> String {
        match self {
            Command::PitFuel { .. } | Command::PitNoFuel => "pit.fuel".into(),
            Command::PitTyres { .. } | Command::PitNoTyres | Command::PitCompound { .. } => {
                "pit.tyres".into()
            }
            Command::PitFastRepair { .. } => "pit.repair".into(),
            Command::PitTearoff { .. } => "pit.tearoff".into(),
            Command::PitClear => "pit.clear".into(),
            Command::Chat { .. } | Command::ChatMacro { .. } => "chat".into(),
            Command::Adjust { id, .. } => format!("adjust.{id}"),
            Command::Record { .. } => "record".into(),
            Command::SetupInstall { .. } => "setup.install".into(),
        }
    }

    /// What the command does, in a few words.
    pub fn describe(&self) -> String {
        match self {
            Command::PitFuel { litres: Some(l) } => format!("fuel {l:.0} L at the stop"),
            Command::PitFuel { litres: None } => "fuel at the stop".into(),
            Command::PitNoFuel => "no fuel at the stop".into(),
            Command::PitTyres { corners, kpa } => format!(
                "change {}{}",
                corners
                    .iter()
                    .map(|c| c.as_str().to_uppercase())
                    .collect::<Vec<_>>()
                    .join(" "),
                kpa.map(|k| format!(" at {k:.0} kPa")).unwrap_or_default()
            ),
            Command::PitNoTyres => "no tyres at the stop".into(),
            Command::PitCompound { compound } => format!("compound {compound}"),
            Command::PitFastRepair { on } => {
                format!("fast repair {}", if *on { "on" } else { "off" })
            }
            Command::PitTearoff { on } => format!("tear-off {}", if *on { "on" } else { "off" }),
            Command::PitClear => "pit requests cleared".into(),
            Command::ChatMacro { number } => format!("chat macro {number}"),
            Command::Record { on } => format!("recording {}", if *on { "on" } else { "off" }),
            Command::Chat { text } => format!("chat: {text}"),
            Command::Adjust { id, value } => format!("{id} to {value}"),
            Command::SetupInstall { from, name } => format!(
                "setup {} among the car's setups",
                name.as_deref().unwrap_or_else(|| file_name(from))
            ),
        }
    }
}

/// The last part of a path, whichever separator it uses.
pub fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Where the game keeps the setups of the car being driven.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetupPlace {
    pub dir: std::path::PathBuf,
    /// The extension of the game's setup files, without the dot.
    pub extension: String,
    /// The setup the car has now, as the game names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loaded: Option<String>,
}

/// What came of a command.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    /// Sent to the game (not: understood, which only telemetry tells).
    pub sent: bool,
    /// What was done, in a few words.
    pub detail: String,
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ControlError {
    #[error("{0} cannot do this")]
    Unsupported(String),
    #[error("not connected to the game: {0}")]
    NotConnected(String),
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Failed(String),
}

/// What talks to one game.
pub trait Controller: Send {
    /// The game's name.
    fn game(&self) -> &str;
    /// Whether this command can be given at all.
    fn supports(&self, cmd: &Command) -> bool;
    /// Gives the command.
    fn send(&mut self, cmd: &Command) -> Result<Outcome, ControlError>;
    /// The command as the game will take it (litres rounded to whole ones,
    /// say), so limits are checked against what is really sent.
    fn as_sent(&self, cmd: &Command) -> Command {
        cmd.clone()
    }
    /// Where the setups of the car being driven are, from the game's own
    /// description of the session; `None` if the game keeps none in files.
    fn setup_place(&self, _info: Option<&serde_json::Value>) -> Option<SetupPlace> {
        None
    }
    /// Whether the game keeps setups in files at all (see `setup_place`).
    fn keeps_setups(&self) -> bool {
        false
    }
}

/// Makes a controller for the game being read, if it takes commands.
pub type ControllerFactory = Box<dyn Fn() -> Option<Box<dyn Controller>> + Send + Sync>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_command_needs_its_capability_and_says_what_it_does() {
        let all = [
            (
                Command::PitFuel { litres: Some(32.4) },
                "pit.fuel",
                "fuel 32 L at the stop",
            ),
            (
                Command::PitFuel { litres: None },
                "pit.fuel",
                "fuel at the stop",
            ),
            (Command::PitNoFuel, "pit.fuel", "no fuel at the stop"),
            (
                Command::PitTyres {
                    corners: vec![Corner::Lf, Corner::Rr],
                    kpa: Some(165.0),
                },
                "pit.tyres",
                "change LF RR at 165 kPa",
            ),
            (
                Command::PitTyres {
                    corners: Corner::ALL.to_vec(),
                    kpa: None,
                },
                "pit.tyres",
                "change LF RF LR RR",
            ),
            (Command::PitNoTyres, "pit.tyres", "no tyres at the stop"),
            (
                Command::PitCompound {
                    compound: "1".into(),
                },
                "pit.tyres",
                "compound 1",
            ),
            (
                Command::PitFastRepair { on: true },
                "pit.repair",
                "fast repair on",
            ),
            (
                Command::PitFastRepair { on: false },
                "pit.repair",
                "fast repair off",
            ),
            (
                Command::PitTearoff { on: true },
                "pit.tearoff",
                "tear-off on",
            ),
            (
                Command::PitTearoff { on: false },
                "pit.tearoff",
                "tear-off off",
            ),
            (Command::PitClear, "pit.clear", "pit requests cleared"),
            (Command::Chat { text: "hi".into() }, "chat", "chat: hi"),
            (Command::ChatMacro { number: 3 }, "chat", "chat macro 3"),
            (
                Command::Adjust {
                    id: "brake_bias".into(),
                    value: 55.5,
                },
                "adjust.brake_bias",
                "brake_bias to 55.5",
            ),
            (Command::Record { on: true }, "record", "recording on"),
            (Command::Record { on: false }, "record", "recording off"),
            (
                Command::SetupInstall {
                    from: r"C:\Users\me\Downloads\race.sto".into(),
                    name: None,
                },
                "setup.install",
                "setup race.sto among the car's setups",
            ),
            (
                Command::SetupInstall {
                    from: "/tmp/a/race.sto".into(),
                    name: Some("vr/sprint.sto".into()),
                },
                "setup.install",
                "setup vr/sprint.sto among the car's setups",
            ),
        ];
        for (cmd, cap, said) in all {
            assert_eq!(
                (cmd.capability(), cmd.describe()),
                (cap.into(), said.into())
            );
        }
        assert_eq!(Corner::ALL.map(Corner::as_str), ["lf", "rf", "lr", "rr"]);
    }

    #[test]
    fn commands_read_as_json_by_name() {
        let c: Command =
            serde_json::from_str(r#"{"command": "pit_tyres", "corners": ["lf", "rr"]}"#).unwrap();
        assert_eq!(
            c,
            Command::PitTyres {
                corners: vec![Corner::Lf, Corner::Rr],
                kpa: None
            }
        );
        assert_eq!(
            serde_json::to_value(Command::Adjust {
                id: "abs".into(),
                value: 2.0
            })
            .unwrap(),
            serde_json::json!({"command": "adjust", "id": "abs", "value": 2.0})
        );
        assert_eq!(
            ControlError::Unsupported("x".into()).to_string(),
            "x cannot do this"
        );
        assert_eq!(
            ControlError::NotConnected("y".into()).to_string(),
            "not connected to the game: y"
        );
    }

    #[test]
    fn a_game_keeps_no_setup_files_unless_it_says() {
        struct Plain;
        impl Controller for Plain {
            fn game(&self) -> &str {
                "plain"
            }
            fn supports(&self, _: &Command) -> bool {
                false
            }
            fn send(&mut self, _: &Command) -> Result<Outcome, ControlError> {
                Err(ControlError::Unsupported("plain".into()))
            }
        }
        let p = Plain;
        assert!(!p.keeps_setups());
        let fuel = Command::PitFuel { litres: Some(32.6) };
        assert_eq!(p.as_sent(&fuel), fuel);
        assert_eq!(p.setup_place(Some(&serde_json::json!({}))), None);
        assert_eq!(file_name("a/b\\c.sto"), "c.sto");
        assert_eq!(file_name("plain.sto"), "plain.sto");
    }
}
