//! The UI font of vr-radio (Noto Sans JP as static weights, renamed; see
//! `crates/vr-radio/assets/fonts`), so kanji and kana come from one family.

pub const FAMILY: &str = "VR Radio Sans";

pub const FILES: [&[u8]; 3] = [
    include_bytes!("../../vr-radio/assets/fonts/VRRadioSans-Regular.ttf"),
    include_bytes!("../../vr-radio/assets/fonts/VRRadioSans-Medium.ttf"),
    include_bytes!("../../vr-radio/assets/fonts/VRRadioSans-Bold.ttf"),
];
