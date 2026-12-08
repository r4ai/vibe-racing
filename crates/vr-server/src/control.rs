//! What the agent may tell the game, and telling it. Capabilities are set
//! before the race (`control.json`): each command is done at once (`auto`),
//! done only when the call says the driver agreed (`ask`), or never (`deny`),
//! within limits. Everything done or refused is an event.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use vr_core::{Command, ControlError, Controller};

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
    /// `chat`, `record`, `adjust.<id>`, or `adjust.*` for every setting.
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

/// Without `control.json`: the pit crew's list, the in-car settings and the
/// recording are done at once (there is no time to ask in a race); what
/// others read (chat) waits for the driver's yes.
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

/// Where the capabilities are written: `VR_CONTROL`, else next to the
/// discovery file.
pub fn policy_path() -> PathBuf {
    std::env::var_os("VR_CONTROL")
        .filter(|p| !p.is_empty())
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

/// Everything the game can be told, under the policy.
pub struct Control {
    pub policy: Policy,
    controller: Option<Box<dyn Controller>>,
    keys: Option<Box<dyn Keys>>,
    sent: Vec<Instant>,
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
        }
    }

    fn throttle(&mut self) -> Result<(), Refusal> {
        let now = Instant::now();
        self.sent
            .retain(|t| now.duration_since(*t) < Duration::from_secs(60));
        if self.sent.len() >= self.policy.per_minute as usize {
            return Err(Refusal::TooMany(self.policy.per_minute));
        }
        self.sent.push(now);
        Ok(())
    }

    /// Gives a command. `value_now` reads an in-car setting from the latest
    /// telemetry (for settings changed with keys).
    pub fn run(
        &mut self,
        req: &ControlRequest,
        value_now: &dyn Fn(&str) -> Option<f64>,
    ) -> Result<ControlReport, ControlFailure> {
        let cmd = &req.command;
        let cap = cmd.capability();
        self.policy.allows(cmd, req.confirmed)?;
        let unable = ControlFailure::Unable;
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
        let keys = self.keys.as_mut().ok_or_else(|| unable("no keys".into()))?;
        adjust(keys.as_mut(), &binding, id, *value, value_now, SETTLE)
            .map(|(from, to)| ControlReport {
                capability: cap,
                done: true,
                detail: format!("{id} {from} -> {to}"),
                from: Some(from),
                to: Some(to),
            })
            .map_err(unable)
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
/// steps to), watching the telemetry after each press.
pub fn adjust(
    keys: &mut dyn Keys,
    binding: &Binding,
    id: &str,
    target: f64,
    value_now: &dyn Fn(&str) -> Option<f64>,
    settle: Duration,
) -> Result<(f64, f64), String> {
    let from = value_now(id).ok_or_else(|| format!("the game does not show `{id}`"))?;
    let mut now = from;
    let mut last_gap = (target - now).abs();
    for _ in 0..MAX_PRESSES {
        if (target - now).abs() < 1e-6 {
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
        let gap = (target - next).abs();
        // Past the target: the step is coarser than asked; keep the nearer.
        if gap > last_gap {
            let back = if target > next {
                &binding.up
            } else {
                &binding.down
            };
            if (target - now).abs() <= gap {
                keys.press(back).map_err(|e| e.to_string())?;
                std::thread::sleep(settle);
                now = value_now(id).unwrap_or(now);
            } else {
                now = next;
            }
            break;
        }
        now = next;
        last_gap = gap;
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
            adjust(&mut k, &binding(), "bb", 55.5, &read, Duration::ZERO),
            Ok((54.0, 55.5))
        );
        assert_eq!(pressed.get(), 3);
        assert_eq!(
            adjust(&mut k, &binding(), "bb", 54.5, &read, Duration::ZERO),
            Ok((55.5, 54.5))
        );
        assert_eq!(pressed.get(), 5);
        // Already there: nothing pressed.
        assert_eq!(
            adjust(&mut k, &binding(), "bb", 54.5, &read, Duration::ZERO),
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
            adjust(&mut k, &binding(), "bb", 55.4, &read, Duration::ZERO),
            Ok((54.0, 55.0))
        );
        // 56.6 is nearer 57 than 56.
        assert_eq!(
            adjust(&mut k, &binding(), "bb", 56.6, &read, Duration::ZERO),
            Ok((55.0, 57.0))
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
        let e = adjust(&mut k, &binding(), "tc", 5.0, &read, Duration::ZERO).unwrap_err();
        assert!(e.contains("did not move"), "{e}");
        let e = adjust(&mut k, &binding(), "tc", 5.0, &|_| None, Duration::ZERO).unwrap_err();
        assert!(e.contains("does not show"), "{e}");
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
        let r = c.run(&req(Command::PitClear, true), &none).unwrap();
        assert_eq!(
            (r.done, r.detail.as_str()),
            (false, "would: pit requests cleared")
        );
        assert_eq!(sent.get(), 0);
        let r = c.run(&req(Command::PitClear, false), &none).unwrap();
        assert_eq!((r.done, r.capability.as_str()), (true, "pit.clear"));
        c.run(&req(Command::PitNoFuel, false), &none).unwrap();
        let e = c.run(&req(Command::PitNoFuel, false), &none).unwrap_err();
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
            )
            .unwrap_err()
            .to_string();
        assert!(e.contains("no key binding for `abs`"), "{e}");
        let mut none_game = Control::new(policy(r#"{"default": "auto"}"#), None, None);
        let e = none_game
            .run(&req(Command::PitClear, false), &none)
            .unwrap_err();
        assert_eq!(
            e,
            ControlFailure::Unable("this game cannot do `pit.clear`".into())
        );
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
            )
            .unwrap();
        assert_eq!((r.from, r.to), (Some(2.0), Some(4.0)));
    }
}
