//! The driver's button assignments in Assetto Corsa's `controls.ini`
//! (`Documents\Assetto Corsa\cfg\controls.ini`): read into a profile and
//! written from one ([`vr_core::bind`]).
//!
//! Each control is a section (`[GEARUP]`) with `JOY` (an index into
//! `[CONTROLLERS]`, whose `CONn` is the device's name and `PGUIDn` its
//! DirectInput product GUID), `BUTTON` (DirectInput's, from 0) and `KEY` (a
//! Windows virtual-key code in hex). Axes have `JOY` and `AXLE`. Every
//! other line is left as it was.

use std::path::{Path, PathBuf};

use vr_core::bind::{Action, Applied, Axis, AxisInput, Change, Input, Profile, Read, Skipped, Usb};
use vr_core::keys;

/// Where the game keeps it, under the user's Documents.
pub fn controls_path(documents: &Path) -> PathBuf {
    documents
        .join("Assetto Corsa")
        .join("cfg")
        .join("controls.ini")
}

/// The section of each action Assetto Corsa has.
pub fn section(a: Action) -> Option<&'static str> {
    Some(match a {
        Action::GearUp => "GEARUP",
        Action::GearDown => "GEARDN",
        Action::TcUp => "TCUP",
        Action::TcDown => "TCDN",
        Action::AbsUp => "ABSUP",
        Action::AbsDown => "ABSDN",
        Action::BiasFront => "BALANCEUP",
        Action::BiasRear => "BALANCEDN",
        Action::Starter => "STARTER",
        Action::Headlights => "ACTION_HEADLIGHTS",
        Action::FlashLights => "ACTION_HEADLIGHTS_FLASH",
        Action::Horn => "ACTION_HORN",
        Action::Drs => "DRS",
        Action::Kers => "KERS",
        Action::LookLeft => "GLANCELEFT",
        Action::LookRight => "GLANCERIGHT",
        Action::LookBack => "GLANCEBACK",
        Action::Camera => "ACTION_CHANGE_CAMERA",
        _ => return None,
    })
}

fn axis_section(a: Axis) -> &'static str {
    match a {
        Axis::Steer => "STEER",
        Axis::Throttle => "THROTTLE",
        Axis::Brake => "BRAKES",
        Axis::Clutch => "CLUTCH",
        Axis::Handbrake => "HANDBRAKE",
    }
}

const NOT_IN_GAME: &str = "Assetto Corsa に無い操作";
const MAX_CONTROLLERS: usize = 64;

/// An INI file kept line by line, so what is not touched stays as written.
struct Ini {
    lines: Vec<String>,
    crlf: bool,
}

impl Ini {
    fn parse(text: &str) -> Ini {
        Ini {
            crlf: text.contains("\r\n"),
            lines: text.lines().map(str::to_string).collect(),
        }
    }

    fn text(&self) -> String {
        let nl = if self.crlf { "\r\n" } else { "\n" };
        let mut s = self.lines.join(nl);
        s.push_str(nl);
        s
    }

    fn header(line: &str) -> Option<&str> {
        let t = line.trim();
        t.strip_prefix('[')?.strip_suffix(']').map(str::trim)
    }

    /// The lines of a section: from after its header to the next header.
    fn span(&self, sec: &str) -> Option<(usize, usize)> {
        let start = self
            .lines
            .iter()
            .position(|l| Ini::header(l).is_some_and(|h| h.eq_ignore_ascii_case(sec)))?;
        let end = self.lines[start + 1..]
            .iter()
            .position(|l| Ini::header(l).is_some())
            .map_or(self.lines.len(), |i| start + 1 + i);
        Some((start + 1, end))
    }

    fn key_line(&self, sec: &str, key: &str) -> Option<usize> {
        let (a, b) = self.span(sec)?;
        (a..b).find(|&i| {
            self.lines[i]
                .split_once('=')
                .is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case(key))
        })
    }

    /// A value without its `; comment`.
    fn get(&self, sec: &str, key: &str) -> Option<&str> {
        let i = self.key_line(sec, key)?;
        let (_, v) = self.lines[i].split_once('=')?;
        Some(v.split(';').next().unwrap_or("").trim())
    }

    fn int(&self, sec: &str, key: &str) -> Option<i64> {
        self.get(sec, key)?.parse().ok()
    }

    fn set(&mut self, sec: &str, key: &str, value: &str) {
        let line = format!("{key}={value}");
        if let Some(i) = self.key_line(sec, key) {
            self.lines[i] = line;
            return;
        }
        match self.span(sec) {
            Some((a, b)) => {
                // After the section's last line with something on it.
                let at = (a..b)
                    .rev()
                    .find(|&i| !self.lines[i].trim().is_empty())
                    .map_or(a, |i| i + 1);
                self.lines.insert(at, line);
            }
            None => {
                if self.lines.last().is_some_and(|l| !l.trim().is_empty()) {
                    self.lines.push(String::new());
                }
                self.lines.push(format!("[{sec}]"));
                self.lines.push(line);
            }
        }
    }

    fn sections(&self) -> Vec<String> {
        self.lines
            .iter()
            .filter_map(|l| Ini::header(l).map(str::to_string))
            .collect()
    }
}

/// The devices `[CONTROLLERS]` lists, by `JOY` index.
fn controllers(ini: &Ini) -> Devices {
    let mut out = Vec::new();
    // DirectInput lists far fewer; the bound keeps a broken file finite.
    for n in 0..MAX_CONTROLLERS {
        let Some(name) = ini.get("CONTROLLERS", &format!("CON{n}")) else {
            break;
        };
        let usb = ini
            .get("CONTROLLERS", &format!("PGUID{n}"))
            .and_then(Usb::from_product_guid);
        out.push((name.to_string(), usb));
    }
    out
}

/// The bindings in `controls.ini`, as a profile named `name`.
pub fn read(text: &str, name: &str) -> Read {
    let ini = Ini::parse(text);
    let devs = controllers(&ini);
    let mut profile = Profile {
        name: name.to_string(),
        ..Default::default()
    };
    let mut skipped = Vec::new();
    let device = |p: &mut Profile, joy: i64| {
        let (n, usb) = devs.get(usize::try_from(joy).ok()?)?;
        Some(p.adopt(n, *usb, None))
    };
    for a in Axis::ALL {
        let sec = axis_section(a);
        let (Some(joy), Some(axle)) = (ini.int(sec, "JOY"), ini.int(sec, "AXLE")) else {
            continue;
        };
        if joy < 0 || !(0..8).contains(&axle) {
            continue;
        }
        match device(&mut profile, joy) {
            Some(id) => {
                profile.axes.insert(
                    a,
                    AxisInput {
                        device: id,
                        axis: axle as u8,
                    },
                );
            }
            None => skipped.push(Skipped {
                what: a.id().into(),
                why: format!("JOY={joy} が [CONTROLLERS] に無い"),
            }),
        }
    }
    for a in Action::ALL {
        let Some(sec) = section(a) else { continue };
        let joy = ini.int(sec, "JOY").unwrap_or(-1);
        let button = ini.int(sec, "BUTTON").unwrap_or(-1);
        if joy >= 0 && (0..128).contains(&button) {
            match device(&mut profile, joy) {
                Some(id) => {
                    profile.buttons.insert(
                        a,
                        Input::Button {
                            device: id,
                            button: button as u16 + 1,
                        },
                    );
                }
                None => skipped.push(Skipped {
                    what: a.id().into(),
                    why: format!("JOY={joy} が [CONTROLLERS] に無い"),
                }),
            }
            continue;
        }
        let key = ini
            .get(sec, "KEY")
            .and_then(|k| k.strip_prefix("0x").or_else(|| k.strip_prefix("0X")))
            .and_then(|h| u16::from_str_radix(h, 16).ok());
        if let Some(n) = key.and_then(keys::name) {
            profile.buttons.insert(a, Input::Key(n));
        }
    }
    Read { profile, skipped }
}

type Devices = Vec<(String, Option<Usb>)>;

/// The `JOY` index of a profile device, added to `[CONTROLLERS]` if new.
fn joy_of(ini: &mut Ini, devs: &mut Devices, profile: &Profile, id: &str) -> Result<i64, String> {
    let d = profile
        .device(id)
        .ok_or_else(|| format!("デバイス `{id}` がプロファイルに無い"))?;
    if let Some(i) = devs.iter().position(|(n, u)| d.matches(n, *u)) {
        return Ok(i as i64);
    }
    let usb = d.usb.ok_or_else(|| {
        format!(
            "{} が controls.ini に無く、USB ID も分からない（一度ゲームで繋ぐか usb を書く）",
            d.name
        )
    })?;
    let n = devs.len();
    ini.set("CONTROLLERS", &format!("CON{n}"), &d.name);
    ini.set("CONTROLLERS", &format!("PGUID{n}"), &usb.product_guid());
    devs.push((d.name.clone(), Some(usb)));
    Ok(n as i64)
}

/// A `JOY` index in profile words: the profile's id for the device, else
/// one made from its name.
fn dev_id(profile: &Profile, devs: &Devices, joy: i64) -> String {
    usize::try_from(joy)
        .ok()
        .and_then(|j| devs.get(j))
        .map(|(n, u)| {
            profile
                .devices
                .iter()
                .find(|d| d.matches(n, *u))
                .map_or_else(|| vr_core::bind::slug(n), |d| d.id.clone())
        })
        .unwrap_or_else(|| format!("joy{joy}"))
}

/// A (`JOY`, `BUTTON`) pair in profile words (none: unbound).
fn describe(profile: &Profile, devs: &Devices, joy: i64, button: i64) -> Option<String> {
    (joy >= 0 && button >= 0).then(|| format!("{}:{}", dev_id(profile, devs, joy), button + 1))
}

/// `controls.ini` with the profile written in. Buttons the profile takes
/// are freed from whatever else had them.
pub fn apply(text: &str, profile: &Profile) -> Applied {
    let mut ini = Ini::parse(text);
    let mut changes = Vec::new();
    let mut skipped = Vec::new();
    let mut devs = controllers(&ini);

    if let Some(m) = ini.get("HEADER", "INPUT_METHOD")
        && !m.eq_ignore_ascii_case("WHEEL")
    {
        skipped.push(Skipped {
            what: "input_method".into(),
            why: format!("入力方式が {m}（ハンドルの割り当ては WHEEL のときだけ使われる）"),
        });
    }

    for (a, input) in &profile.axes {
        let sec = axis_section(*a);
        let joy = match joy_of(&mut ini, &mut devs, profile, &input.device) {
            Ok(j) => j,
            Err(why) => {
                skipped.push(Skipped {
                    what: a.id().into(),
                    why,
                });
                continue;
            }
        };
        let before = (ini.int(sec, "JOY"), ini.int(sec, "AXLE"));
        if before != (Some(joy), Some(i64::from(input.axis))) {
            ini.set(sec, "JOY", &joy.to_string());
            ini.set(sec, "AXLE", &input.axis.to_string());
            changes.push(Change {
                what: a.id().into(),
                from: match before {
                    (Some(j), Some(x)) if j >= 0 && (0..8).contains(&x) => Some(format!(
                        "{}:{}",
                        dev_id(profile, &devs, j),
                        vr_core::bind::AXIS_NAMES[x as usize]
                    )),
                    _ => None,
                },
                to: Some(input.to_string()),
            });
        }
    }

    let ours: Vec<&str> = profile.buttons.keys().filter_map(|a| section(*a)).collect();
    for (a, input) in &profile.buttons {
        let Some(sec) = section(*a) else {
            skipped.push(Skipped {
                what: a.id().into(),
                why: NOT_IN_GAME.into(),
            });
            continue;
        };
        match input {
            Input::Button { device, button } => {
                let joy = match joy_of(&mut ini, &mut devs, profile, device) {
                    Ok(j) => j,
                    Err(why) => {
                        skipped.push(Skipped {
                            what: a.id().into(),
                            why,
                        });
                        continue;
                    }
                };
                let b = i64::from(*button) - 1;
                // The button is freed from controls the profile does not set.
                for other in ini.sections() {
                    if ours.iter().any(|o| o.eq_ignore_ascii_case(&other)) {
                        continue;
                    }
                    if ini.int(&other, "JOY") == Some(joy) && ini.int(&other, "BUTTON") == Some(b) {
                        ini.set(&other, "JOY", "-1");
                        ini.set(&other, "BUTTON", "-1");
                        changes.push(Change {
                            what: other.clone(),
                            from: Some(input.to_string()),
                            to: None,
                        });
                    }
                }
                let before = describe(
                    profile,
                    &devs,
                    ini.int(sec, "JOY").unwrap_or(-1),
                    ini.int(sec, "BUTTON").unwrap_or(-1),
                );
                if before.as_deref() != Some(&input.to_string()) {
                    ini.set(sec, "JOY", &joy.to_string());
                    ini.set(sec, "BUTTON", &b.to_string());
                    changes.push(Change {
                        what: a.id().into(),
                        from: before,
                        to: Some(input.to_string()),
                    });
                }
            }
            Input::Key(k) => {
                let chord = match keys::parse(k) {
                    Ok(c) => c,
                    Err(e) => {
                        skipped.push(Skipped {
                            what: a.id().into(),
                            why: e.to_string(),
                        });
                        continue;
                    }
                };
                if !chord.mods.is_empty() {
                    skipped.push(Skipped {
                        what: a.id().into(),
                        why: "Assetto Corsa のキー割り当ては Ctrl・Shift・Alt と組み合わせられない"
                            .into(),
                    });
                    continue;
                }
                let value = format!("0x{:X}", chord.key);
                let before = ini.get(sec, "KEY").map(str::to_string);
                let before_key = before
                    .as_deref()
                    .and_then(|k| k.strip_prefix("0x").or_else(|| k.strip_prefix("0X")))
                    .and_then(|h| u16::from_str_radix(h, 16).ok());
                if before_key != Some(chord.key) {
                    ini.set(sec, "KEY", &value);
                    changes.push(Change {
                        what: a.id().into(),
                        from: before_key.and_then(keys::name).map(|n| format!("key:{n}")),
                        to: Some(input.to_string()),
                    });
                }
            }
            Input::Hat { .. } => skipped.push(Skipped {
                what: a.id().into(),
                why: "Assetto Corsa の controls.ini はハット（POV）を割り当てられない".into(),
            }),
        }
    }
    Applied {
        text: ini.text(),
        changes,
        skipped,
    }
}

/// Assetto Corsa EVO keeps its controls where no tool has documented them
/// yet: the driver sets them in the game's menu, with these names.
pub fn evo_menu(a: Action) -> Option<&'static str> {
    Some(match a {
        Action::GearUp => "Shift Up",
        Action::GearDown => "Shift Down",
        Action::TcUp => "Traction Control Up",
        Action::TcDown => "Traction Control Down",
        Action::AbsUp => "ABS Up",
        Action::AbsDown => "ABS Down",
        Action::BiasFront => "Brake Balance Forward",
        Action::BiasRear => "Brake Balance Rearward",
        Action::EngineMapUp => "Engine Map Up",
        Action::EngineMapDown => "Engine Map Down",
        Action::PitLimiter => "Pit Speed Limiter",
        Action::Ignition => "Ignition",
        Action::Starter => "Starter",
        Action::Headlights => "Headlights",
        Action::FlashLights => "Flash Headlights",
        Action::Wipers => "Wipers",
        Action::Horn => "Horn",
        Action::LookLeft => "Look Left",
        Action::LookRight => "Look Right",
        Action::LookBack => "Look Back",
        Action::Camera => "Change Camera",
        Action::Pause => "Pause",
        _ => return None,
    })
}

pub fn evo_axis_menu(a: Axis) -> Option<&'static str> {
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
    use vr_core::bind::Device;

    const FILE: &str = "[HEADER]\r\nINPUT_METHOD=WHEEL\r\n\r\n[CONTROLLERS]\r\nCON0=Simucube 2 Pro\r\nPGUID0=0D6016D0-0000-0000-0000-504944564944\r\nCON1=Button Box\r\nPGUID1=12345678-0000-0000-0000-504944564944\r\n\r\n[STEER]\r\nJOY=0\r\nAXLE=0\r\nLOCK=900\r\n\r\n[BRAKES]\r\nJOY=-1\r\nAXLE=-1\r\nGAMMA=2.4\r\n\r\n[GEARUP]\r\nJOY=0\r\nBUTTON=4\r\nKEY=-1\r\nXBOXBUTTON=A\r\n\r\n[GEARDN]\r\nJOY=0\r\nBUTTON=5\r\n\r\n[TCUP]\r\nJOY=-1\r\nBUTTON=-1\r\nKEY=0x54 ; T\r\n\r\n[ACTION_HORN]\r\nJOY=1\r\nBUTTON=2\r\n\r\n[ABSUP]\r\nJOY=0\r\nKEY=0x41\r\n\r\n[ABSDN]\r\nBUTTON=3\r\n\r\n[ACTION_HEADLIGHTS]\r\nJOY=-1\r\nBUTTON=4\r\nKEY=0x0\r\n\r\n[CLUTCH]\r\nJOY=-1\r\nAXLE=2\r\n\r\n[DRS]\r\nJOY=7\r\nBUTTON=1\r\n";

    fn c(
        what: &str,
        from: Option<&str>,
        to: Option<&str>,
    ) -> (String, Option<String>, Option<String>) {
        (
            what.into(),
            from.map(str::to_string),
            to.map(str::to_string),
        )
    }

    fn wheel() -> Device {
        Device {
            id: "wheel".into(),
            name: "Simucube 2 Pro".into(),
            usb: Some(Usb::from_data1(0x0D60_16D0)),
            instance: None,
        }
    }

    #[test]
    fn the_file_reads_as_a_profile() {
        let r = read(FILE, "GT3");
        let p = &r.profile;
        assert_eq!(p.name, "GT3");
        assert_eq!(
            serde_json::to_string(&p.devices).unwrap(),
            r#"[{"id":"simucube-2-pro","name":"Simucube 2 Pro","usb":"16D0:0D60"},{"id":"button-box","name":"Button Box","usb":"5678:1234"}]"#
        );
        assert_eq!(
            serde_json::to_string(&p.buttons).unwrap(),
            r#"{"gear_up":"simucube-2-pro:5","gear_down":"simucube-2-pro:6","tc_up":"key:T","abs_up":"key:A","horn":"button-box:3"}"#
        );
        assert_eq!(
            serde_json::to_string(&p.axes).unwrap(),
            r#"{"steer":"simucube-2-pro:x"}"#
        );
        assert_eq!(
            r.skipped,
            vec![Skipped {
                what: "drs".into(),
                why: "JOY=7 が [CONTROLLERS] に無い".into()
            }]
        );
    }

    #[test]
    fn a_profile_goes_in_and_frees_the_buttons_it_takes() {
        let mut p = Profile {
            name: "GT3".into(),
            devices: vec![wheel()],
            ..Default::default()
        };
        // Gear up stays; gear down moves to the button the horn had... on
        // the wheel the horn is not, so the horn keeps its own.
        p.buttons.insert(Action::GearUp, "wheel:5".parse().unwrap());
        p.buttons
            .insert(Action::GearDown, "wheel:7".parse().unwrap());
        p.buttons.insert(Action::AbsUp, "wheel:6".parse().unwrap());
        p.buttons
            .insert(Action::AbsDown, "wheel:9".parse().unwrap());
        p.buttons
            .insert(Action::Headlights, "wheel:10".parse().unwrap());
        p.buttons.insert(Action::TcUp, "key:F5".parse().unwrap());
        p.axes.insert(Axis::Brake, "wheel:z".parse().unwrap());
        p.axes.insert(Axis::Clutch, "wheel:s0".parse().unwrap());
        p.axes.insert(Axis::Steer, "wheel:y".parse().unwrap());
        let out = apply(FILE, &p);
        let got: Vec<(String, Option<String>, Option<String>)> = out
            .changes
            .iter()
            .map(|c| (c.what.clone(), c.from.clone(), c.to.clone()))
            .collect();
        assert_eq!(
            got,
            vec![
                c("steer", Some("wheel:x"), Some("wheel:y")),
                c("brake", None, Some("wheel:z")),
                c("clutch", None, Some("wheel:s0")),
                c("gear_down", Some("wheel:6"), Some("wheel:7")),
                c("tc_up", Some("key:T"), Some("key:F5")),
                c("abs_up", None, Some("wheel:6")),
                c("abs_down", None, Some("wheel:9")),
                c("headlights", None, Some("wheel:10")),
            ]
        );
        assert!(out.skipped.is_empty(), "{:?}", out.skipped);
        let back = read(&out.text, "x");
        let id = &back.profile.devices[0].id;
        assert_eq!(
            back.profile.buttons.get(&Action::AbsUp),
            Some(&Input::Button {
                device: id.clone(),
                button: 6
            })
        );
        assert_eq!(back.profile.axes[&Axis::Brake].axis, 2);
        assert!(
            out.text
                .contains("[ABSUP]\r\nJOY=0\r\nKEY=0x41\r\nBUTTON=5\r\n"),
            "{}",
            out.text
        );
        assert!(out.text.contains("KEY=0x74\r\n"));
        // What was not touched stays as written.
        assert!(out.text.contains("XBOXBUTTON=A\r\n"));
        assert!(out.text.contains("GAMMA=2.4\r\n"));
        assert!(out.text.ends_with("\r\n"));
        // Applying again changes nothing.
        let again = apply(&out.text, &p);
        assert!(again.changes.is_empty(), "{:?}", again.changes);
        assert_eq!(again.text, out.text);
    }

    #[test]
    fn a_button_taken_from_a_control_the_profile_does_not_set_is_cleared() {
        let mut p = Profile {
            devices: vec![
                wheel(),
                Device {
                    id: "box".into(),
                    name: "Button Box".into(),
                    usb: None,
                    instance: None,
                },
            ],
            ..Default::default()
        };
        p.buttons.insert(Action::LookLeft, "box:3".parse().unwrap());
        let out = apply(FILE, &p);
        assert_eq!(
            out.changes,
            vec![
                Change {
                    what: "ACTION_HORN".into(),
                    from: Some("box:3".into()),
                    to: None
                },
                Change {
                    what: "look_left".into(),
                    from: None,
                    to: Some("box:3".into())
                },
            ]
        );
        assert!(
            out.text
                .contains("[ACTION_HORN]\r\nJOY=-1\r\nBUTTON=-1\r\n")
        );
        assert!(
            out.text.ends_with("[GLANCELEFT]\r\nJOY=1\r\nBUTTON=2\r\n"),
            "{}",
            out.text
        );
    }

    #[test]
    fn a_new_device_is_listed_by_its_usb_id() {
        let mut p = Profile::default();
        p.devices.push(Device {
            id: "pedals".into(),
            name: "Heusinkveld Sprint".into(),
            usb: Some(Usb {
                vid: 0x30B7,
                pid: 0x1001,
            }),
            instance: None,
        });
        p.devices.push(Device {
            id: "mystery".into(),
            name: "Mystery".into(),
            usb: None,
            instance: None,
        });
        p.axes.insert(Axis::Throttle, "pedals:y".parse().unwrap());
        p.buttons.insert(Action::Kers, "mystery:1".parse().unwrap());
        p.buttons.insert(Action::Pause, "pedals:1".parse().unwrap());
        p.buttons
            .insert(Action::Drs, "pedals:hat1:up".parse().unwrap());
        p.buttons
            .insert(Action::Horn, "key:Ctrl+H".parse().unwrap());
        let out = apply(FILE, &p);
        assert!(
            out.text.contains(
                "CON2=Heusinkveld Sprint\r\nPGUID2=100130B7-0000-0000-0000-504944564944\r\n"
            ),
            "{}",
            out.text
        );
        assert!(out.text.contains("[THROTTLE]\r\nJOY=2\r\nAXLE=1\r\n"));
        let why: Vec<(&str, &str)> = out
            .skipped
            .iter()
            .map(|s| (s.what.as_str(), s.why.as_str()))
            .collect();
        assert_eq!(
            why,
            vec![
                (
                    "horn",
                    "Assetto Corsa のキー割り当ては Ctrl・Shift・Alt と組み合わせられない"
                ),
                (
                    "drs",
                    "Assetto Corsa の controls.ini はハット（POV）を割り当てられない"
                ),
                (
                    "kers",
                    "Mystery が controls.ini に無く、USB ID も分からない（一度ゲームで繋ぐか usb を書く）"
                ),
                ("pause", NOT_IN_GAME),
            ]
        );
    }

    #[test]
    fn a_keyboard_or_pad_setup_is_said_to_ignore_wheel_bindings() {
        let file = FILE.replace("INPUT_METHOD=WHEEL", "INPUT_METHOD=X360");
        let out = apply(&file, &Profile::default());
        assert_eq!(out.skipped[0].what, "input_method");
        assert_eq!(
            out.skipped[0].why,
            "入力方式が X360（ハンドルの割り当ては WHEEL のときだけ使われる）"
        );
        assert_eq!(out.text, file);
    }

    #[test]
    fn every_action_has_its_own_section() {
        let got: Vec<(&str, &str)> = Action::ALL
            .into_iter()
            .filter_map(|a| section(a).map(|s| (a.id(), s)))
            .collect();
        assert_eq!(
            got,
            vec![
                ("gear_up", "GEARUP"),
                ("gear_down", "GEARDN"),
                ("tc_up", "TCUP"),
                ("tc_down", "TCDN"),
                ("abs_up", "ABSUP"),
                ("abs_down", "ABSDN"),
                ("bias_front", "BALANCEUP"),
                ("bias_rear", "BALANCEDN"),
                ("starter", "STARTER"),
                ("headlights", "ACTION_HEADLIGHTS"),
                ("flash_lights", "ACTION_HEADLIGHTS_FLASH"),
                ("horn", "ACTION_HORN"),
                ("drs", "DRS"),
                ("kers", "KERS"),
                ("look_left", "GLANCELEFT"),
                ("look_right", "GLANCERIGHT"),
                ("look_back", "GLANCEBACK"),
                ("camera", "ACTION_CHANGE_CAMERA"),
            ]
        );
    }

    #[test]
    fn a_section_ends_at_the_next_header() {
        let ini = Ini::parse("; c\n[A]\nX=1\n[B]\nY=2 ; two\n[C]\n");
        assert_eq!(ini.get("A", "X"), Some("1"));
        assert_eq!(ini.get("A", "Y"), None);
        assert_eq!(ini.get("B", "Y"), Some("2"));
        assert_eq!(ini.span("A"), Some((2, 3)));
        assert_eq!(ini.span("C"), Some((6, 6)));
        assert_eq!(ini.sections(), vec!["A", "B", "C"]);
    }

    #[test]
    fn controllers_are_listed_until_the_first_gap() {
        let mut text = "[CONTROLLERS]\n".to_string();
        for n in 0..70 {
            text.push_str(&format!("CON{n}=D{n}\n"));
        }
        assert_eq!(controllers(&Ini::parse(&text)).len(), MAX_CONTROLLERS);
        let gap = controllers(&Ini::parse("[CONTROLLERS]\nCON0=A\nCON2=C\n"));
        assert_eq!(gap, vec![("A".to_string(), None)]);
    }

    #[test]
    fn missing_sections_and_keys_are_added() {
        let mut ini = Ini::parse("[A]\nX=1\n\n[B]\n");
        ini.set("A", "Y", "2");
        ini.set("B", "Z", "3");
        ini.set("C", "W", "4");
        ini.set("a", "x", "5");
        assert_eq!(ini.text(), "[A]\nx=5\nY=2\n\n[B]\nZ=3\n\n[C]\nW=4\n");
        assert_eq!(ini.get("c", "w"), Some("4"));
        assert_eq!(ini.get("C", "V"), None);
        assert_eq!(ini.get("D", "V"), None);
        let mut empty = Ini::parse("");
        empty.set("S", "K", "v");
        assert_eq!(empty.text(), "[S]\nK=v\n");
    }

    #[test]
    fn the_file_is_under_documents() {
        assert_eq!(
            controls_path(Path::new("D")),
            Path::new("D")
                .join("Assetto Corsa")
                .join("cfg")
                .join("controls.ini")
        );
    }

    #[test]
    fn evo_names_its_menu_entries() {
        assert_eq!(evo_menu(Action::GearUp), Some("Shift Up"));
        assert_eq!(evo_menu(Action::Drs), None);
        let named: std::collections::BTreeSet<&str> =
            Action::ALL.into_iter().filter_map(evo_menu).collect();
        assert_eq!(named.len(), 22);
        assert_eq!(evo_axis_menu(Axis::Brake), Some("Brake"));
    }
}
