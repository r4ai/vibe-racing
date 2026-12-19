//! One set of button assignments for every game: what each button of the
//! driver's wheel does (shift, TC, ABS, bias...), written once and put into
//! each game's own controls file by that game's adapter.
//!
//! A [`Profile`] names the devices by product (so it survives a new USB port
//! or a reinstall) and binds [`Action`]s to their buttons and [`Axis`] to
//! their axes. Button numbers are the ones Windows' game controller panel
//! shows (from 1); adapters turn them into the game's own (DirectInput, from
//! 0).

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// What a button does in the car, in the same words for every game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    GearUp,
    GearDown,
    TcUp,
    TcDown,
    TcCutUp,
    TcCutDown,
    AbsUp,
    AbsDown,
    /// Brake bias towards the front.
    BiasFront,
    /// Brake bias towards the rear.
    BiasRear,
    EngineMapUp,
    EngineMapDown,
    PitLimiter,
    Ignition,
    Starter,
    Headlights,
    FlashLights,
    RainLight,
    Wipers,
    IndicatorLeft,
    IndicatorRight,
    Horn,
    Drs,
    Kers,
    LookLeft,
    LookRight,
    LookBack,
    Camera,
    MfdNext,
    MfdPrev,
    DisplayUp,
    DisplayDown,
    Pause,
}

impl Action {
    pub const ALL: [Action; 33] = [
        Action::GearUp,
        Action::GearDown,
        Action::TcUp,
        Action::TcDown,
        Action::TcCutUp,
        Action::TcCutDown,
        Action::AbsUp,
        Action::AbsDown,
        Action::BiasFront,
        Action::BiasRear,
        Action::EngineMapUp,
        Action::EngineMapDown,
        Action::PitLimiter,
        Action::Ignition,
        Action::Starter,
        Action::Headlights,
        Action::FlashLights,
        Action::RainLight,
        Action::Wipers,
        Action::IndicatorLeft,
        Action::IndicatorRight,
        Action::Horn,
        Action::Drs,
        Action::Kers,
        Action::LookLeft,
        Action::LookRight,
        Action::LookBack,
        Action::Camera,
        Action::MfdNext,
        Action::MfdPrev,
        Action::DisplayUp,
        Action::DisplayDown,
        Action::Pause,
    ];

    /// The id in profiles and on the command line (`gear_up`).
    pub fn id(self) -> &'static str {
        match self {
            Action::GearUp => "gear_up",
            Action::GearDown => "gear_down",
            Action::TcUp => "tc_up",
            Action::TcDown => "tc_down",
            Action::TcCutUp => "tc_cut_up",
            Action::TcCutDown => "tc_cut_down",
            Action::AbsUp => "abs_up",
            Action::AbsDown => "abs_down",
            Action::BiasFront => "bias_front",
            Action::BiasRear => "bias_rear",
            Action::EngineMapUp => "engine_map_up",
            Action::EngineMapDown => "engine_map_down",
            Action::PitLimiter => "pit_limiter",
            Action::Ignition => "ignition",
            Action::Starter => "starter",
            Action::Headlights => "headlights",
            Action::FlashLights => "flash_lights",
            Action::RainLight => "rain_light",
            Action::Wipers => "wipers",
            Action::IndicatorLeft => "indicator_left",
            Action::IndicatorRight => "indicator_right",
            Action::Horn => "horn",
            Action::Drs => "drs",
            Action::Kers => "kers",
            Action::LookLeft => "look_left",
            Action::LookRight => "look_right",
            Action::LookBack => "look_back",
            Action::Camera => "camera",
            Action::MfdNext => "mfd_next",
            Action::MfdPrev => "mfd_prev",
            Action::DisplayUp => "display_up",
            Action::DisplayDown => "display_down",
            Action::Pause => "pause",
        }
    }

    /// Its name for the driver.
    pub fn label(self) -> &'static str {
        match self {
            Action::GearUp => "シフトアップ",
            Action::GearDown => "シフトダウン",
            Action::TcUp => "TC +",
            Action::TcDown => "TC −",
            Action::TcCutUp => "TC カット +",
            Action::TcCutDown => "TC カット −",
            Action::AbsUp => "ABS +",
            Action::AbsDown => "ABS −",
            Action::BiasFront => "ブレーキバランス 前",
            Action::BiasRear => "ブレーキバランス 後",
            Action::EngineMapUp => "エンジンマップ +",
            Action::EngineMapDown => "エンジンマップ −",
            Action::PitLimiter => "ピットリミッター",
            Action::Ignition => "イグニッション",
            Action::Starter => "スターター",
            Action::Headlights => "ヘッドライト",
            Action::FlashLights => "パッシング",
            Action::RainLight => "レインライト",
            Action::Wipers => "ワイパー",
            Action::IndicatorLeft => "ウインカー 左",
            Action::IndicatorRight => "ウインカー 右",
            Action::Horn => "ホーン",
            Action::Drs => "DRS",
            Action::Kers => "KERS",
            Action::LookLeft => "左を見る",
            Action::LookRight => "右を見る",
            Action::LookBack => "後ろを見る",
            Action::Camera => "カメラ切替",
            Action::MfdNext => "MFD 次",
            Action::MfdPrev => "MFD 前",
            Action::DisplayUp => "ディスプレイ 上",
            Action::DisplayDown => "ディスプレイ 下",
            Action::Pause => "ポーズ",
        }
    }

    pub fn from_id(id: &str) -> Option<Action> {
        Action::ALL.into_iter().find(|a| a.id() == id)
    }
}

/// An analogue control.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    Steer,
    Throttle,
    Brake,
    Clutch,
    Handbrake,
}

impl Axis {
    pub const ALL: [Axis; 5] = [
        Axis::Steer,
        Axis::Throttle,
        Axis::Brake,
        Axis::Clutch,
        Axis::Handbrake,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Axis::Steer => "steer",
            Axis::Throttle => "throttle",
            Axis::Brake => "brake",
            Axis::Clutch => "clutch",
            Axis::Handbrake => "handbrake",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Axis::Steer => "ステアリング",
            Axis::Throttle => "アクセル",
            Axis::Brake => "ブレーキ",
            Axis::Clutch => "クラッチ",
            Axis::Handbrake => "サイドブレーキ",
        }
    }

    pub fn from_id(id: &str) -> Option<Axis> {
        Axis::ALL.into_iter().find(|a| a.id() == id)
    }
}

/// A device's USB vendor and product, as DirectInput's product GUID holds
/// them (`{PPPPVVVV-0000-0000-0000-504944564944}`). Written `16D0:0D60`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Usb {
    pub vid: u16,
    pub pid: u16,
}

impl Usb {
    /// From the first part of a product GUID (`0x0D5F16D0`).
    pub fn from_data1(data1: u32) -> Usb {
        Usb {
            vid: (data1 & 0xFFFF) as u16,
            pid: (data1 >> 16) as u16,
        }
    }

    pub fn data1(self) -> u32 {
        u32::from(self.pid) * 0x1_0000 + u32::from(self.vid)
    }

    /// From a product GUID, braces optional. Only the PIDVID kind (the one
    /// DirectInput gives USB devices) carries a USB id.
    pub fn from_product_guid(guid: &str) -> Option<Usb> {
        let g = guid.trim().trim_start_matches('{').trim_end_matches('}');
        let (first, rest) = g.split_once('-')?;
        if !rest.eq_ignore_ascii_case("0000-0000-0000-504944564944") || first.len() != 8 {
            return None;
        }
        u32::from_str_radix(first, 16).ok().map(Usb::from_data1)
    }

    /// The product GUID, upper case, without braces.
    pub fn product_guid(self) -> String {
        format!("{:08X}-0000-0000-0000-504944564944", self.data1())
    }
}

impl fmt::Display for Usb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04X}:{:04X}", self.vid, self.pid)
    }
}

impl FromStr for Usb {
    type Err = String;
    fn from_str(s: &str) -> Result<Usb, String> {
        let bad = || format!("`{s}` is not a USB id (VID:PID in hex, like 16D0:0D60)");
        let (v, p) = s.trim().split_once(':').ok_or_else(bad)?;
        let hex = |x: &str| {
            (x.len() == 4)
                .then(|| u16::from_str_radix(x, 16).ok())
                .flatten()
        };
        Ok(Usb {
            vid: hex(v).ok_or_else(bad)?,
            pid: hex(p).ok_or_else(bad)?,
        })
    }
}

impl Serialize for Usb {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Usb {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Usb, D::Error> {
        String::deserialize(d)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

/// A wheel, a button box, pedals: what the profile's inputs name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    /// The short name the inputs use (`wheel` in `wheel:6`).
    pub id: String,
    /// The product name Windows gives it (`Simucube 2 Pro`).
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usb: Option<Usb>,
    /// DirectInput's instance GUID on this computer, when a game's file
    /// gave it (games that key devices by instance need it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
}

impl Device {
    /// Whether a game's device is this one: same USB id, else same name.
    pub fn matches(&self, name: &str, usb: Option<Usb>) -> bool {
        match (self.usb, usb) {
            (Some(a), Some(b)) => a == b,
            _ => self.name.trim().eq_ignore_ascii_case(name.trim()),
        }
    }
}

/// A hat switch direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Hat {
    Up,
    Right,
    Down,
    Left,
}

impl Hat {
    /// DirectInput's angle, hundredths of a degree clockwise from up.
    pub fn centidegrees(self) -> u32 {
        match self {
            Hat::Up => 0,
            Hat::Right => 9000,
            Hat::Down => 18000,
            Hat::Left => 27000,
        }
    }

    pub fn from_centidegrees(v: i64) -> Option<Hat> {
        Some(match v {
            0 => Hat::Up,
            9000 => Hat::Right,
            18000 => Hat::Down,
            27000 => Hat::Left,
            _ => return None,
        })
    }

    fn id(self) -> &'static str {
        match self {
            Hat::Up => "up",
            Hat::Right => "right",
            Hat::Down => "down",
            Hat::Left => "left",
        }
    }
}

/// What the driver presses. Written `wheel:6` (button 6 of `wheel`),
/// `wheel:hat1:up` (the first hat pushed up) or `key:Ctrl+T`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Input {
    /// A button, numbered from 1 as Windows shows it.
    Button { device: String, button: u16 },
    /// A hat (POV) direction; hats numbered from 1.
    Hat { device: String, hat: u8, dir: Hat },
    /// A key with its modifiers, as `vr_core::keys::parse` reads it.
    Key(String),
}

impl Input {
    pub fn device(&self) -> Option<&str> {
        match self {
            Input::Button { device, .. } | Input::Hat { device, .. } => Some(device),
            Input::Key(_) => None,
        }
    }
}

impl fmt::Display for Input {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Input::Button { device, button } => write!(f, "{device}:{button}"),
            Input::Hat { device, hat, dir } => write!(f, "{device}:hat{hat}:{}", dir.id()),
            Input::Key(k) => write!(f, "key:{k}"),
        }
    }
}

impl FromStr for Input {
    type Err = String;
    fn from_str(s: &str) -> Result<Input, String> {
        let bad =
            || format!("`{s}` is not an input (like `wheel:6`, `wheel:hat1:up` or `key:Ctrl+T`)");
        let s = s.trim();
        if let Some(k) = s.strip_prefix("key:") {
            crate::keys::parse(k).map_err(|e| e.to_string())?;
            return Ok(Input::Key(k.trim().to_string()));
        }
        let mut parts = s.split(':');
        let device = parts.next().filter(|d| valid_id(d)).ok_or_else(bad)?;
        let what = parts.next().ok_or_else(bad)?;
        let input = if let Some(n) = what.strip_prefix("hat") {
            let hat: u8 = n.parse().ok().filter(|h| *h >= 1).ok_or_else(bad)?;
            let dir = match parts.next() {
                Some("up") => Hat::Up,
                Some("right") => Hat::Right,
                Some("down") => Hat::Down,
                Some("left") => Hat::Left,
                _ => return Err(bad()),
            };
            Input::Hat {
                device: device.into(),
                hat,
                dir,
            }
        } else {
            let button: u16 = what
                .parse()
                .ok()
                .filter(|b| (1..=128).contains(b))
                .ok_or_else(bad)?;
            Input::Button {
                device: device.into(),
                button,
            }
        };
        if parts.next().is_some() {
            return Err(bad());
        }
        Ok(input)
    }
}

/// A device id: letters, digits, `-` and `_`.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id != "key"
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The short id a device gets when a game brings it in: what it is
/// (`wheel`, `pedals`, `shifter`, `handbrake`, `box`), so inputs read
/// `wheel:6`; a device that says none of that keeps its name's slug.
pub fn kind_id(name: &str) -> String {
    let n = name.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    if has(&["pedal"]) {
        "pedals".into()
    } else if has(&["shifter", "sequential", "h-pattern"]) {
        "shifter".into()
    } else if has(&["handbrake", "hand brake"]) {
        "handbrake".into()
    } else if has(&["button box", "buttonbox"]) {
        "box".into()
    } else if has(&[
        "wheel",
        "base",
        "rim",
        "simucube",
        "fanatec",
        "moza",
        "simagic",
        "thrustmaster",
        "logitech",
        "asetek",
    ]) {
        "wheel".into()
    } else {
        slug(name)
    }
}

/// A short device id made from a product name (`Simucube 2 Pro` →
/// `simucube-2-pro`).
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() || out == "key" {
        "device".into()
    } else {
        out
    }
}

/// DirectInput's axes, in its order (`x` is 0, `s1` is 7).
pub const AXIS_NAMES: [&str; 8] = ["x", "y", "z", "rx", "ry", "rz", "s0", "s1"];

/// An analogue input: `pedals:z`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AxisInput {
    pub device: String,
    /// DirectInput's axis index, 0 to 7 (see [`AXIS_NAMES`]).
    pub axis: u8,
}

impl fmt::Display for AxisInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = AXIS_NAMES.get(usize::from(self.axis)).unwrap_or(&"?");
        write!(f, "{}:{name}", self.device)
    }
}

impl FromStr for AxisInput {
    type Err = String;
    fn from_str(s: &str) -> Result<AxisInput, String> {
        let bad = || format!("`{s}` is not an axis (like `pedals:z`; axes x y z rx ry rz s0 s1)");
        let (device, axis) = s.trim().split_once(':').ok_or_else(bad)?;
        if !valid_id(device) {
            return Err(bad());
        }
        let axis = AXIS_NAMES
            .iter()
            .position(|n| n.eq_ignore_ascii_case(axis))
            .ok_or_else(bad)? as u8;
        Ok(AxisInput {
            device: device.into(),
            axis,
        })
    }
}

macro_rules! serde_as_string {
    ($t:ty) => {
        impl Serialize for $t {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.collect_str(self)
            }
        }
        impl<'de> Deserialize<'de> for $t {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<$t, D::Error> {
                String::deserialize(d)?
                    .parse()
                    .map_err(serde::de::Error::custom)
            }
        }
    };
}
serde_as_string!(Input);
serde_as_string!(AxisInput);

/// One set of assignments (`GT3`, `formula`...).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    #[serde(default)]
    pub devices: Vec<Device>,
    #[serde(default)]
    pub buttons: BTreeMap<Action, Input>,
    #[serde(default)]
    pub axes: BTreeMap<Axis, AxisInput>,
}

/// Something wrong in a profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    /// The action or axis (`gear_up`), or the device id.
    pub what: String,
    pub why: String,
}

impl Profile {
    pub fn device(&self, id: &str) -> Option<&Device> {
        self.devices.iter().find(|d| d.id == id)
    }

    /// Inputs naming no device, devices named twice, one input doing two
    /// things.
    pub fn problems(&self) -> Vec<Problem> {
        let mut out = Vec::new();
        let mut seen_ids = std::collections::BTreeSet::new();
        for d in &self.devices {
            if !valid_id(&d.id) {
                out.push(Problem {
                    what: d.id.clone(),
                    why: "使えない ID（英数字・- ・_ のみ）".into(),
                });
            }
            if !seen_ids.insert(d.id.as_str()) {
                out.push(Problem {
                    what: d.id.clone(),
                    why: "同じ ID のデバイスが 2 つ".into(),
                });
            }
        }
        let mut used: BTreeMap<&Input, Action> = BTreeMap::new();
        for (action, input) in &self.buttons {
            if let Some(dev) = input.device()
                && self.device(dev).is_none()
            {
                out.push(Problem {
                    what: action.id().into(),
                    why: format!("デバイス `{dev}` がプロファイルに無い"),
                });
            }
            if let Some(first) = used.insert(input, *action) {
                out.push(Problem {
                    what: action.id().into(),
                    why: format!("{input} は {} にも割り当て済み", first.label()),
                });
            }
        }
        for (axis, input) in &self.axes {
            if self.device(&input.device).is_none() {
                out.push(Problem {
                    what: axis.id().into(),
                    why: format!("デバイス `{}` がプロファイルに無い", input.device),
                });
            }
        }
        out
    }

    /// Adds a game's device, or finds the one it is; returns its id.
    pub fn adopt(&mut self, name: &str, usb: Option<Usb>, instance: Option<&str>) -> String {
        if let Some(d) = self.devices.iter_mut().find(|d| d.matches(name, usb)) {
            if d.usb.is_none() {
                d.usb = usb;
            }
            if d.instance.is_none() {
                d.instance = instance.map(str::to_string);
            }
            return d.id.clone();
        }
        let base = kind_id(name);
        let id = std::iter::once(base.clone())
            .chain((2..=self.devices.len() + 1).map(|n| format!("{base}-{n}")))
            .find(|id| self.device(id).is_none())
            .expect("an id is free");
        self.devices.push(Device {
            id: id.clone(),
            name: name.trim().to_string(),
            usb,
            instance: instance.map(str::to_string),
        });
        id
    }
}

/// One line of what writing a profile into a game changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Change {
    /// The action or axis id, or the game's own name for a binding the
    /// profile does not know but whose button it takes.
    pub what: String,
    /// The game's binding before, in profile words (none: unbound).
    pub from: Option<String>,
    pub to: Option<String>,
}

/// A profile entry the game's file cannot take, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Skipped {
    pub what: String,
    pub why: String,
}

/// A game's controls file with a profile written in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    pub text: String,
    pub changes: Vec<Change>,
    pub skipped: Vec<Skipped>,
}

/// What a game's file has bound, in profile words, and what it holds that
/// a profile cannot say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    pub profile: Profile,
    pub skipped: Vec<Skipped>,
}

/// The text encodings games write their files in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Utf8 { bom: bool },
    Utf16Le { bom: bool },
}

/// Reads a game's text file: UTF-8 or UTF-16 LE, with or without a BOM
/// (Kunos writes its JSON as UTF-16).
pub fn decode(bytes: &[u8]) -> Result<(String, Encoding), String> {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        let s = std::str::from_utf8(rest).map_err(|e| e.to_string())?;
        return Ok((s.to_string(), Encoding::Utf8 { bom: true }));
    }
    let utf16 = |b: &[u8], bom| {
        if !b.len().is_multiple_of(2) {
            return Err("odd length for UTF-16".to_string());
        }
        let units: Vec<u16> = b
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        String::from_utf16(&units)
            .map(|s| (s, Encoding::Utf16Le { bom }))
            .map_err(|e| e.to_string())
    };
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return utf16(rest, true);
    }
    // ASCII text in UTF-16 LE without a BOM: every second byte is zero.
    if bytes.len() >= 2 && bytes[1] == 0 && bytes[0] != 0 {
        return utf16(bytes, false);
    }
    let s = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    Ok((s.to_string(), Encoding::Utf8 { bom: false }))
}

/// Writes text back the way [`decode`] found it.
pub fn encode(text: &str, enc: Encoding) -> Vec<u8> {
    match enc {
        Encoding::Utf8 { bom } => {
            let mut out = if bom { vec![0xEF, 0xBB, 0xBF] } else { vec![] };
            out.extend_from_slice(text.as_bytes());
            out
        }
        Encoding::Utf16Le { bom } => {
            let mut out = if bom { vec![0xFF, 0xFE] } else { vec![] };
            for u in text.encode_utf16() {
                out.extend_from_slice(&u.to_le_bytes());
            }
            out
        }
    }
}

/// A step of setting a game by hand, for games whose controls file cannot
/// be written: where in the game's menu, and what to press there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GuideStep {
    /// The action or axis id.
    pub what: String,
    /// The game's name for it in its controls menu.
    pub menu: String,
    /// What to press (or move), in the driver's words.
    pub press: String,
}

/// The steps for a game, from its menu names (`None`: the game has no such
/// control, said in `skipped`).
pub fn guide(
    profile: &Profile,
    button: impl Fn(Action) -> Option<&'static str>,
    axis: impl Fn(Axis) -> Option<&'static str>,
) -> (Vec<GuideStep>, Vec<Skipped>) {
    let mut steps = Vec::new();
    let mut skipped = Vec::new();
    let name = |id: &str| {
        profile
            .device(id)
            .map(|d| d.name.clone())
            .unwrap_or_else(|| id.to_string())
    };
    for (a, input) in &profile.axes {
        match axis(*a) {
            Some(menu) => steps.push(GuideStep {
                what: a.id().into(),
                menu: menu.into(),
                press: format!(
                    "{} の {} 軸を動かす",
                    name(&input.device),
                    AXIS_NAMES[usize::from(input.axis).min(7)].to_uppercase()
                ),
            }),
            None => skipped.push(Skipped {
                what: a.id().into(),
                why: "このゲームに無い操作".into(),
            }),
        }
    }
    for (a, input) in &profile.buttons {
        let Some(menu) = button(*a) else {
            skipped.push(Skipped {
                what: a.id().into(),
                why: "このゲームに無い操作".into(),
            });
            continue;
        };
        let press = match input {
            Input::Button { device, button } => format!("{} のボタン {button}", name(device)),
            Input::Hat { device, hat, dir } => {
                let d = match dir {
                    Hat::Up => "上",
                    Hat::Right => "右",
                    Hat::Down => "下",
                    Hat::Left => "左",
                };
                format!("{} のハット {hat} を{d}", name(device))
            }
            Input::Key(k) => format!("キー {k}"),
        };
        steps.push(GuideStep {
            what: a.id().into(),
            menu: menu.into(),
            press,
        });
    }
    (steps, skipped)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wheel() -> Device {
        Device {
            id: "wheel".into(),
            name: "Simucube 2 Pro".into(),
            usb: Some(Usb {
                vid: 0x16D0,
                pid: 0x0D60,
            }),
            instance: None,
        }
    }

    #[test]
    fn inputs_read_and_write_as_the_same_text() {
        for s in [
            "wheel:6",
            "wheel:128",
            "box-1:hat1:up",
            "w:hat2:left",
            "key:Ctrl+T",
            "key:3",
        ] {
            assert_eq!(s.parse::<Input>().unwrap().to_string(), s);
        }
        assert_eq!(
            "wheel:6".parse::<Input>().unwrap(),
            Input::Button {
                device: "wheel".into(),
                button: 6
            }
        );
        assert_eq!(
            "w:hat1:right".parse::<Input>().unwrap(),
            Input::Hat {
                device: "w".into(),
                hat: 1,
                dir: Hat::Right
            }
        );
        assert_eq!(
            "w:hat2:down".parse::<Input>().unwrap(),
            Input::Hat {
                device: "w".into(),
                hat: 2,
                dir: Hat::Down
            }
        );
        for bad in [
            "wheel",
            "wheel:0",
            "wheel:129",
            "wheel:x",
            ":3",
            "wheel:hat0:up",
            "wheel:hat1",
            "wheel:hat1:in",
            "wheel:3:4",
            "key:Hyper",
            "a b:1",
        ] {
            assert!(bad.parse::<Input>().is_err(), "{bad}");
        }
        assert_eq!(
            "wheel:0".parse::<Input>().unwrap_err(),
            "`wheel:0` is not an input (like `wheel:6`, `wheel:hat1:up` or `key:Ctrl+T`)"
        );
    }

    #[test]
    fn a_key_input_must_be_a_key_name() {
        assert_eq!("key:F5".parse::<Input>().unwrap(), Input::Key("F5".into()));
        assert!("key:F25".parse::<Input>().is_err());
    }

    #[test]
    fn axes_are_named_as_directinput_orders_them() {
        let a: AxisInput = "pedals:Rz".parse().unwrap();
        assert_eq!(a.axis, 5);
        assert_eq!(a.to_string(), "pedals:rz");
        assert_eq!("p:x".parse::<AxisInput>().unwrap().axis, 0);
        assert_eq!("p:s1".parse::<AxisInput>().unwrap().axis, 7);
        for bad in ["p", "p:w", ":x", "p:8"] {
            assert!(bad.parse::<AxisInput>().is_err(), "{bad}");
        }
    }

    #[test]
    fn usb_ids_come_from_directinput_product_guids() {
        let u = Usb::from_product_guid("{C29B046D-0000-0000-0000-504944564944}").unwrap();
        assert_eq!(
            u,
            Usb {
                vid: 0x046D,
                pid: 0xC29B
            }
        );
        assert_eq!(u.to_string(), "046D:C29B");
        assert_eq!(u.product_guid(), "C29B046D-0000-0000-0000-504944564944");
        assert_eq!(
            Usb::from_data1(224401104),
            Usb {
                vid: 0x16D0,
                pid: 0x0D60
            }
        );
        assert_eq!(Usb::from_data1(224401104).data1(), 224401104);
        assert_eq!(
            Usb {
                vid: 0xFFFF,
                pid: 0xFFFF
            }
            .data1(),
            0xFFFF_FFFF
        );
        assert_eq!(
            Usb::from_product_guid("c29b046d-0000-0000-0000-504944564944"),
            Some(u)
        );
        assert_eq!(
            Usb::from_product_guid("33371800-6C21-11E9-8001-444553540000"),
            None
        );
        assert_eq!(Usb::from_product_guid("C29B046D"), None);
        assert_eq!(
            Usb::from_product_guid("C29B04-0000-0000-0000-504944564944"),
            None
        );
        assert_eq!(
            "16d0:0d5f".parse::<Usb>().unwrap(),
            Usb {
                vid: 0x16D0,
                pid: 0x0D5F
            }
        );
        for bad in ["16D0", "16D0:D5F", "XXXX:0000", "16D00:0D5F"] {
            assert!(bad.parse::<Usb>().is_err(), "{bad}");
        }
    }

    #[test]
    fn a_profile_reads_as_written() {
        let mut p = Profile {
            name: "GT3".into(),
            devices: vec![wheel()],
            ..Default::default()
        };
        p.buttons.insert(Action::GearUp, "wheel:6".parse().unwrap());
        p.buttons
            .insert(Action::TcUp, "key:Ctrl+T".parse().unwrap());
        p.axes.insert(Axis::Steer, "wheel:x".parse().unwrap());
        let json = serde_json::to_string(&p).unwrap();
        assert_eq!(
            json,
            r#"{"name":"GT3","devices":[{"id":"wheel","name":"Simucube 2 Pro","usb":"16D0:0D60"}],"buttons":{"gear_up":"wheel:6","tc_up":"key:Ctrl+T"},"axes":{"steer":"wheel:x"}}"#
        );
        assert_eq!(serde_json::from_str::<Profile>(&json).unwrap(), p);
        assert!(p.problems().is_empty());
    }

    #[test]
    fn every_action_has_its_own_id() {
        for a in Action::ALL {
            assert_eq!(Action::from_id(a.id()), Some(a));
            let json = serde_json::to_string(&a).unwrap();
            assert_eq!(json, format!("\"{}\"", a.id()));
        }
        let labels: std::collections::BTreeSet<&str> =
            Action::ALL.iter().map(|a| a.label()).collect();
        assert_eq!(labels.len(), Action::ALL.len());
        assert_eq!(Action::GearUp.label(), "シフトアップ");
        assert_eq!(Action::BiasFront.label(), "ブレーキバランス 前");
        for a in Axis::ALL {
            assert_eq!(Axis::from_id(a.id()), Some(a));
            assert_eq!(
                serde_json::to_string(&a).unwrap(),
                format!("\"{}\"", a.id())
            );
            assert!(!a.label().is_empty());
        }
        let labels: std::collections::BTreeSet<&str> =
            Axis::ALL.iter().map(|a| a.label()).collect();
        assert_eq!(labels.len(), Axis::ALL.len());
        assert_eq!(Axis::Handbrake.label(), "サイドブレーキ");
        assert_eq!(Action::from_id("nope"), None);
        assert_eq!(Axis::from_id("nope"), None);
    }

    #[test]
    fn problems_name_missing_devices_and_doubled_inputs() {
        let mut p = Profile {
            name: "x".into(),
            devices: vec![wheel(), wheel()],
            ..Default::default()
        };
        p.buttons.insert(Action::GearUp, "wheel:6".parse().unwrap());
        p.buttons.insert(Action::TcUp, "wheel:6".parse().unwrap());
        p.buttons.insert(Action::AbsUp, "box:1".parse().unwrap());
        p.axes.insert(Axis::Brake, "pedals:z".parse().unwrap());
        let got: Vec<(String, String)> =
            p.problems().into_iter().map(|q| (q.what, q.why)).collect();
        assert_eq!(
            got,
            vec![
                ("wheel".into(), "同じ ID のデバイスが 2 つ".into()),
                (
                    "tc_up".into(),
                    "wheel:6 は シフトアップ にも割り当て済み".into()
                ),
                (
                    "abs_up".into(),
                    "デバイス `box` がプロファイルに無い".into()
                ),
                (
                    "brake".into(),
                    "デバイス `pedals` がプロファイルに無い".into()
                ),
            ]
        );
    }

    #[test]
    fn a_device_id_is_checked() {
        let mut p = Profile::default();
        p.devices.push(Device {
            id: "a b".into(),
            ..wheel()
        });
        assert_eq!(p.problems()[0].why, "使えない ID（英数字・- ・_ のみ）");
    }

    #[test]
    fn adopting_a_device_finds_it_by_usb_then_by_name() {
        let mut p = Profile {
            devices: vec![wheel()],
            ..Default::default()
        };
        let other_name = p.adopt(
            "SC2 Pro",
            Some(Usb {
                vid: 0x16D0,
                pid: 0x0D60,
            }),
            Some("{G}"),
        );
        assert_eq!(other_name, "wheel");
        assert_eq!(p.devices[0].instance.as_deref(), Some("{G}"));
        assert_eq!(p.adopt(" simucube 2 pro ", None, None), "wheel");
        assert_eq!(
            p.adopt("Simucube 2 Pro", Some(Usb { vid: 1, pid: 2 }), None),
            "wheel-2"
        );
        assert_eq!(
            p.adopt("Simucube 2 Pro!", Some(Usb { vid: 1, pid: 3 }), None),
            "wheel-3"
        );
        assert_eq!(
            p.adopt("Simucube 2 Pro?", Some(Usb { vid: 1, pid: 4 }), None),
            "wheel-4"
        );
        assert_eq!(p.devices.len(), 4);
        let mut same = Profile::default();
        for (pid, id) in [(1, "a"), (2, "a-2"), (3, "a-3")] {
            assert_eq!(same.adopt("A", Some(Usb { vid: 0, pid }), None), id);
        }
        let mut q = Profile::default();
        q.adopt("Heusinkveld Pedals", None, None);
        assert_eq!(q.devices[0].usb, None);
        q.adopt("Heusinkveld Pedals", Some(Usb { vid: 9, pid: 9 }), None);
        assert_eq!(q.devices[0].usb, Some(Usb { vid: 9, pid: 9 }));
    }

    #[test]
    fn devices_are_named_by_what_they_are() {
        let ids: Vec<String> = [
            "Simucube 2 Pro",
            "FANATEC Podium Wheel Base DD1",
            "Heusinkveld Sim Pedals Sprint",
            "Fanatec ClubSport Pedals V3",
            "Fanatec ClubSport Shifter SQ",
            "Heusinkveld Handbrake",
            "Button Box",
            "Logitech G29",
            "Generic HID",
        ]
        .iter()
        .map(|n| kind_id(n))
        .collect();
        assert_eq!(
            ids,
            vec![
                "wheel",
                "wheel",
                "pedals",
                "pedals",
                "shifter",
                "handbrake",
                "box",
                "wheel",
                "generic-hid"
            ]
        );
        let mut p = Profile::default();
        assert_eq!(p.adopt("Simucube 2 Pro", None, None), "wheel");
        assert_eq!(p.adopt("Moza R9", None, None), "wheel-2");
    }

    #[test]
    fn slugs_are_short_ids() {
        assert_eq!(slug("Simucube 2 Pro"), "simucube-2-pro");
        assert_eq!(slug("  Fanatec / ClubSport  "), "fanatec-clubsport");
        assert_eq!(slug("!!!"), "device");
        assert_eq!(slug("KEY"), "device");
        assert!(valid_id(&slug("Ä wheel")));
        assert!(valid_id("a_b-1"));
        assert!(!valid_id("a.b"));
        assert!(!valid_id("key"));
        assert!(!valid_id(""));
    }

    #[test]
    fn files_go_back_in_the_encoding_they_came_in() {
        for (bytes, enc) in [
            (b"ab".to_vec(), Encoding::Utf8 { bom: false }),
            (
                vec![0xEF, 0xBB, 0xBF, b'a', b'b'],
                Encoding::Utf8 { bom: true },
            ),
            (
                vec![0xFF, 0xFE, b'a', 0, b'b', 0],
                Encoding::Utf16Le { bom: true },
            ),
            (vec![b'a', 0, b'b', 0], Encoding::Utf16Le { bom: false }),
        ] {
            let (text, got) = decode(&bytes).unwrap();
            assert_eq!(text, "ab");
            assert_eq!(got, enc);
            assert_eq!(encode(&text, got), bytes);
        }
        assert!(decode(&[0xFF, 0xFE, b'a']).is_err());
        assert!(decode(&[0xC3]).is_err());
        assert!(decode(&[0xEF, 0xBB, 0xBF, 0xC3]).is_err());
        assert_eq!(decode(b"").unwrap().1, Encoding::Utf8 { bom: false });
        assert_eq!(
            decode(&[b'a', 0]).unwrap(),
            ("a".to_string(), Encoding::Utf16Le { bom: false })
        );
        assert_eq!(decode(&[0, 0]).unwrap().1, Encoding::Utf8 { bom: false });
        assert_eq!(
            decode(b"a").unwrap(),
            ("a".to_string(), Encoding::Utf8 { bom: false })
        );
    }

    #[test]
    fn hats_are_directinput_angles() {
        for h in [Hat::Up, Hat::Right, Hat::Down, Hat::Left] {
            assert_eq!(Hat::from_centidegrees(i64::from(h.centidegrees())), Some(h));
        }
        assert_eq!(Hat::Left.centidegrees(), 27000);
        assert_eq!(Hat::from_centidegrees(4500), None);
    }

    #[test]
    fn a_guide_says_where_in_the_menu_and_what_to_press() {
        let mut p = Profile {
            devices: vec![wheel()],
            ..Default::default()
        };
        p.buttons.insert(Action::GearUp, "wheel:6".parse().unwrap());
        p.buttons
            .insert(Action::Drs, "wheel:hat1:left".parse().unwrap());
        p.buttons.insert(Action::TcUp, "key:F5".parse().unwrap());
        p.buttons.insert(Action::Horn, "ghost:2".parse().unwrap());
        p.axes.insert(Axis::Steer, "wheel:x".parse().unwrap());
        p.axes.insert(Axis::Handbrake, "wheel:s0".parse().unwrap());
        let (steps, skipped) = guide(
            &p,
            |a| match a {
                Action::GearUp => Some("Shift Up"),
                Action::Drs => Some("DRS"),
                Action::TcUp => Some("TC +"),
                Action::Horn => Some("Horn"),
                _ => None,
            },
            |a| (a == Axis::Steer).then_some("Steering"),
        );
        let got: Vec<(&str, &str, &str)> = steps
            .iter()
            .map(|s| (s.what.as_str(), s.menu.as_str(), s.press.as_str()))
            .collect();
        assert_eq!(
            got,
            vec![
                ("steer", "Steering", "Simucube 2 Pro の X 軸を動かす"),
                ("gear_up", "Shift Up", "Simucube 2 Pro のボタン 6"),
                ("tc_up", "TC +", "キー F5"),
                ("horn", "Horn", "ghost のボタン 2"),
                ("drs", "DRS", "Simucube 2 Pro のハット 1 を左"),
            ]
        );
        assert_eq!(
            skipped,
            vec![Skipped {
                what: "handbrake".into(),
                why: "このゲームに無い操作".into()
            }]
        );
    }
}
