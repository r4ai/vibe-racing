//! The demo race takes the pit crew's commands as a game would, so the
//! commands can be tried, and tested, without one.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use vr_core::{Command, ControlError, Controller, Outcome, SetupPlace};

/// Takes every command but the in-car settings (the demo car has no keys)
/// and keeps what it was told. Its setups are in `setups`, by default
/// `VR_SYNTH_SETUPS` or `vr-synthetic-setups` in the temporary folder.
#[derive(Debug, Clone, Default)]
pub struct SynthController {
    pub told: Arc<Mutex<Vec<Command>>>,
    pub setups: Option<PathBuf>,
}

impl Controller for SynthController {
    fn game(&self) -> &str {
        "synthetic"
    }

    fn supports(&self, cmd: &Command) -> bool {
        !matches!(cmd, Command::Adjust { .. } | Command::SetupInstall { .. })
    }

    fn setup_place(&self, _info: Option<&serde_json::Value>) -> Option<SetupPlace> {
        Some(SetupPlace {
            dir: self
                .setups
                .clone()
                .unwrap_or_else(|| setups_in(std::env::var_os("VR_SYNTH_SETUPS"))),
            extension: "sto".into(),
            loaded: None,
        })
    }

    fn keeps_setups(&self) -> bool {
        true
    }

    fn send(&mut self, cmd: &Command) -> Result<Outcome, ControlError> {
        if !self.supports(cmd) {
            return Err(ControlError::Unsupported("the demo race".into()));
        }
        if let Ok(mut t) = self.told.lock() {
            t.push(cmd.clone());
        }
        Ok(Outcome {
            sent: true,
            detail: cmd.describe(),
        })
    }
}

/// The demo's setup folder: `set` (`VR_SYNTH_SETUPS`), else a temporary one.
fn setups_in(set: Option<std::ffi::OsString>) -> PathBuf {
    set.filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("vr-synthetic-setups"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_demo_race_keeps_what_it_is_told() {
        let mut c = SynthController::default();
        let told = c.told.clone();
        assert_eq!(c.game(), "synthetic");
        let out = c.send(&Command::PitFuel { litres: Some(30.0) }).unwrap();
        assert_eq!(
            out,
            Outcome {
                sent: true,
                detail: "fuel 30 L at the stop".into()
            }
        );
        let adjust = Command::Adjust {
            id: "brake_bias".into(),
            value: 55.0,
        };
        assert!(!c.supports(&adjust));
        assert!(c.keeps_setups());
        let temp = std::env::temp_dir().join("vr-synthetic-setups");
        assert_eq!(setups_in(None), temp);
        assert_eq!(setups_in(Some("".into())), temp);
        assert_eq!(setups_in(Some("/s".into())), PathBuf::from("/s"));
        let here = SynthController {
            setups: Some("/x".into()),
            ..Default::default()
        };
        assert_eq!(here.setup_place(None).unwrap().dir, PathBuf::from("/x"));
        assert_eq!(
            c.send(&adjust),
            Err(ControlError::Unsupported("the demo race".into()))
        );
        assert_eq!(
            *told.lock().unwrap(),
            vec![Command::PitFuel { litres: Some(30.0) }]
        );
    }
}
