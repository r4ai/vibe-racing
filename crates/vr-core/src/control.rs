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
        }
    }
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
}
