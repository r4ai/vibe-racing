//! The demo race takes the pit crew's commands as a game would, so the
//! commands can be tried, and tested, without one.

use std::sync::{Arc, Mutex};

use vr_core::{Command, ControlError, Controller, Outcome};

/// Takes every command but the in-car settings (the demo car has no keys)
/// and keeps what it was told.
#[derive(Debug, Clone, Default)]
pub struct SynthController {
    pub told: Arc<Mutex<Vec<Command>>>,
}

impl Controller for SynthController {
    fn game(&self) -> &str {
        "synthetic"
    }

    fn supports(&self, cmd: &Command) -> bool {
        !matches!(cmd, Command::Adjust { .. })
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
