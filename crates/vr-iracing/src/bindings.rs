//! iRacing keeps the driver's controls in `Documents\iRacing\controls.cfg`,
//! a binary file with no published layout. Writing it blind could lose
//! every binding, so a profile is set by hand: these are the names of the
//! controls in the game's Options → Controls.

use vr_core::bind::{Action, Axis};

pub fn menu(a: Action) -> Option<&'static str> {
    Some(match a {
        Action::GearUp => "Shift Up",
        Action::GearDown => "Shift Down",
        Action::TcUp => "Traction Control (increase)",
        Action::TcDown => "Traction Control (decrease)",
        Action::AbsUp => "ABS (increase)",
        Action::AbsDown => "ABS (decrease)",
        Action::BiasFront => "Brake Bias (increase)",
        Action::BiasRear => "Brake Bias (decrease)",
        Action::EngineMapUp => "Engine Map / Fuel Mixture (increase)",
        Action::EngineMapDown => "Engine Map / Fuel Mixture (decrease)",
        Action::PitLimiter => "Pit Speed Limiter",
        Action::Ignition => "Ignition",
        Action::Starter => "Starter",
        Action::Headlights => "Headlights",
        Action::FlashLights => "Headlight Flash",
        Action::Wipers => "Windshield Wipers",
        Action::Drs => "DRS",
        Action::LookLeft => "Look Left",
        Action::LookRight => "Look Right",
        Action::Camera => "Cycle Camera",
        Action::MfdNext => "Black Box (next)",
        Action::MfdPrev => "Black Box (previous)",
        Action::Pause => "Pause",
        _ => return None,
    })
}

pub fn axis_menu(a: Axis) -> Option<&'static str> {
    Some(match a {
        Axis::Steer => "Steering",
        Axis::Throttle => "Throttle",
        Axis::Brake => "Brake",
        Axis::Clutch => "Clutch",
        Axis::Handbrake => "Handbrake",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_names_the_usual_controls() {
        assert_eq!(menu(Action::GearUp), Some("Shift Up"));
        assert_eq!(menu(Action::Horn), None);
        assert_eq!(axis_menu(Axis::Clutch), Some("Clutch"));
    }

    #[test]
    fn every_menu_name() {
        let named: Vec<(Action, &str)> = Action::ALL
            .into_iter()
            .filter_map(|a| Some((a, menu(a)?)))
            .collect();
        assert_eq!(
            named,
            vec![
                (Action::GearUp, "Shift Up"),
                (Action::GearDown, "Shift Down"),
                (Action::TcUp, "Traction Control (increase)"),
                (Action::TcDown, "Traction Control (decrease)"),
                (Action::AbsUp, "ABS (increase)"),
                (Action::AbsDown, "ABS (decrease)"),
                (Action::BiasFront, "Brake Bias (increase)"),
                (Action::BiasRear, "Brake Bias (decrease)"),
                (Action::EngineMapUp, "Engine Map / Fuel Mixture (increase)"),
                (
                    Action::EngineMapDown,
                    "Engine Map / Fuel Mixture (decrease)"
                ),
                (Action::PitLimiter, "Pit Speed Limiter"),
                (Action::Ignition, "Ignition"),
                (Action::Starter, "Starter"),
                (Action::Headlights, "Headlights"),
                (Action::FlashLights, "Headlight Flash"),
                (Action::Wipers, "Windshield Wipers"),
                (Action::Drs, "DRS"),
                (Action::LookLeft, "Look Left"),
                (Action::LookRight, "Look Right"),
                (Action::Camera, "Cycle Camera"),
                (Action::MfdNext, "Black Box (next)"),
                (Action::MfdPrev, "Black Box (previous)"),
                (Action::Pause, "Pause"),
            ]
        );
        let axes: Vec<(Axis, Option<&str>)> =
            Axis::ALL.into_iter().map(|a| (a, axis_menu(a))).collect();
        assert_eq!(
            axes,
            vec![
                (Axis::Steer, Some("Steering")),
                (Axis::Throttle, Some("Throttle")),
                (Axis::Brake, Some("Brake")),
                (Axis::Clutch, Some("Clutch")),
                (Axis::Handbrake, Some("Handbrake")),
            ]
        );
    }
}
