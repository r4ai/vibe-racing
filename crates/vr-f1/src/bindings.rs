//! F1 25 keeps the driver's own controls inside its encrypted save; only
//! the shipped presets (the install's `actionmaps` XML) can be read. A
//! profile is set by hand: these are the names in Settings → Controls.

use vr_core::bind::{Action, Axis};

pub fn menu(a: Action) -> Option<&'static str> {
    Some(match a {
        Action::GearUp => "Gear Up",
        Action::GearDown => "Gear Down",
        Action::BiasFront => "Brake Bias (forward)",
        Action::BiasRear => "Brake Bias (rearward)",
        Action::Drs => "DRS",
        Action::Kers => "Overtake",
        Action::PitLimiter => "Pit Limiter",
        Action::MfdNext => "MFD Next",
        Action::MfdPrev => "MFD Previous",
        Action::LookLeft => "Look Left",
        Action::LookRight => "Look Right",
        Action::LookBack => "Look Back",
        Action::Camera => "Change Camera",
        Action::Pause => "Pause",
        _ => return None,
    })
}

pub fn axis_menu(a: Axis) -> Option<&'static str> {
    Some(match a {
        Axis::Steer => "Steer",
        Axis::Throttle => "Accelerate",
        Axis::Brake => "Brake",
        Axis::Clutch => "Clutch",
        Axis::Handbrake => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_names_what_an_f1_car_has() {
        assert_eq!(menu(Action::Drs), Some("DRS"));
        assert_eq!(menu(Action::TcUp), None);
        assert_eq!(axis_menu(Axis::Handbrake), None);
        assert_eq!(axis_menu(Axis::Throttle), Some("Accelerate"));
    }
}
