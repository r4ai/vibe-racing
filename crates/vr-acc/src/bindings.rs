//! The driver's button assignments in Assetto Corsa Competizione's
//! `controls.json` (`Documents\Assetto Corsa Competizione\Config`): read
//! into a profile and written from one ([`vr_core::bind`]).
//!
//! `commandDevices` lists every device the game has seen, each with its
//! `productName`, `productId` (DirectInput's product GUID as
//! `<first part in decimal>-0-0-…`) and `instanceGuid`; its
//! `raceCommandButtonList` binds a `buttonIndex` (DirectInput's, from 0) or a
//! hat (`powIndex`, `powValue` in hundredths of a degree) to an
//! `instantActionCode`, and its `raceCommandAxisList` an `axisIndex` to an
//! `axisCode`. Keys are in `keyboardSettings.raceCommandButtonList` as an
//! `actionType` with an Unreal key name. Everything else stays as it was.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Value, json};
use vr_core::bind::{
    Action, Applied, Axis, AxisInput, Change, Hat, Input, Profile, Read, Skipped, Usb, slug,
};
use vr_core::keys::{self, ALT, CTRL, SHIFT};

/// Where the game keeps it, under the user's Documents.
pub fn controls_path(documents: &Path) -> PathBuf {
    documents
        .join("Assetto Corsa Competizione")
        .join("Config")
        .join("controls.json")
}

/// ACC's action code of each action it has.
pub fn code(a: Action) -> Option<&'static str> {
    Some(match a {
        Action::GearUp => "GearUp",
        Action::GearDown => "GearDown",
        Action::TcUp => "IncreaseTC",
        Action::TcDown => "DecreaseTC",
        Action::TcCutUp => "IncreaseTCCut",
        Action::TcCutDown => "DecreaseTCCut",
        Action::AbsUp => "IncreaseABS",
        Action::AbsDown => "DecreaseABS",
        Action::BiasFront => "IncreaseBrakeBias",
        Action::BiasRear => "DecreaseBrakeBias",
        Action::EngineMapUp => "IncreaseEngineMap",
        Action::EngineMapDown => "DecreaseEngineMap",
        Action::PitLimiter => "PitLimiter",
        Action::Ignition => "IgnitionSequenceOn",
        Action::Starter => "Starter",
        Action::Headlights => "CycleCarLightStages",
        Action::FlashLights => "EnableFlashingLights",
        Action::RainLight => "EnableRainLights",
        Action::Wipers => "CycleWiper",
        Action::IndicatorLeft => "LeftDirectionalLight",
        Action::IndicatorRight => "RightDirectionalLight",
        Action::LookLeft => "LookLeft",
        Action::LookRight => "LookRight",
        Action::Camera => "CycleCamera",
        Action::MfdNext => "CycleHudMfd",
        Action::MfdPrev => "CycleHudMfdPrevious",
        Action::DisplayUp => "DisplayPageUp",
        Action::DisplayDown => "DisplayPageDown",
        Action::Pause => "Pause",
        _ => return None,
    })
}

fn action_of(code_: &str) -> Option<Action> {
    Action::ALL.into_iter().find(|a| code(*a) == Some(code_))
}

fn axis_code(a: Axis) -> &'static str {
    match a {
        Axis::Steer => "Steer",
        Axis::Throttle => "Gas",
        Axis::Brake => "Brake",
        Axis::Clutch => "Clutch",
        Axis::Handbrake => "Handbrake",
    }
}

const NOT_IN_GAME: &str = "ACC に無い操作";
const NONE: &str = "None";

/// Unreal's names of the keys that are neither letters, digits nor
/// function keys.
const UNREAL_NAMED: [(u16, &str); 30] = [
    (0x20, "SpaceBar"),
    (0x0D, "Enter"),
    (0x09, "Tab"),
    (0x1B, "Escape"),
    (0x08, "BackSpace"),
    (0x26, "Up"),
    (0x28, "Down"),
    (0x25, "Left"),
    (0x27, "Right"),
    (0x21, "PageUp"),
    (0x22, "PageDown"),
    (0x24, "Home"),
    (0x23, "End"),
    (0x2D, "Insert"),
    (0x2E, "Delete"),
    (0x6B, "Add"),
    (0x6D, "Subtract"),
    (0x6A, "Multiply"),
    (0x6F, "Divide"),
    (0xBA, "Semicolon"),
    (0xBB, "Equals"),
    (0xBC, "Comma"),
    (0xBD, "Hyphen"),
    (0xBE, "Period"),
    (0xBF, "Slash"),
    (0xC0, "Tilde"),
    (0xDB, "LeftBracket"),
    (0xDC, "Backslash"),
    (0xDD, "RightBracket"),
    (0xDE, "Apostrophe"),
];

/// Unreal's name of a virtual key, as ACC writes keys.
fn unreal_key(vk: u16) -> Option<String> {
    const DIGITS: [&str; 10] = [
        "Zero", "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine",
    ];
    if let Some((_, n)) = UNREAL_NAMED.iter().find(|(c, _)| *c == vk) {
        return Some((*n).to_string());
    }
    match vk {
        0x41..=0x5A => Some(char::from(vk as u8).to_string()),
        0x30..=0x39 => Some(DIGITS[usize::from(vk - 0x30)].to_string()),
        0x60..=0x69 => Some(format!("NumPad{}", DIGITS[usize::from(vk - 0x60)])),
        0x70..=0x7B => Some(format!("F{}", vk - 0x6F)),
        _ => None,
    }
}

fn vk_of_unreal(name: &str) -> Option<u16> {
    (0..=0xFFu16).find(|vk| unreal_key(*vk).as_deref() == Some(name))
}

/// A device's USB id from ACC's `productId`.
fn usb_of(dev: &Value) -> Option<Usb> {
    let id = dev.get("productId")?.as_str()?;
    id.split('-')
        .next()?
        .parse::<u32>()
        .ok()
        .map(Usb::from_data1)
}

fn name_of(dev: &Value) -> &str {
    dev.get("productName").and_then(Value::as_str).unwrap_or("")
}

fn instance_of(dev: &Value) -> Option<&str> {
    dev.get("instanceGuid").and_then(Value::as_str)
}

fn int(v: &Value, key: &str) -> i64 {
    v.get(key).and_then(Value::as_i64).unwrap_or(-1)
}

fn str_of<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or(NONE)
}

/// What an entry of `raceCommandButtonList` is pressed with.
fn entry_input(entry: &Value, device: &str) -> Option<Input> {
    let pov = int(entry, "powIndex");
    if pov >= 0 {
        return Some(Input::Hat {
            device: device.into(),
            hat: u8::try_from(pov + 1).ok()?,
            dir: Hat::from_centidegrees(int(entry, "powValue"))?,
        });
    }
    let b = int(entry, "buttonIndex");
    (0..128).contains(&b).then(|| Input::Button {
        device: device.into(),
        button: b as u16 + 1,
    })
}

fn key_input(entry: &Value) -> Option<Input> {
    let k = entry.get("key")?;
    let vk = vk_of_unreal(k.get("key")?.as_str()?)?;
    let flag = |f: &str| k.get(f).and_then(Value::as_bool).unwrap_or(false);
    let mut name = String::new();
    for (f, m) in [("bCtrl", "Ctrl"), ("bShift", "Shift"), ("bAlt", "Alt")] {
        if flag(f) {
            name.push_str(m);
            name.push('+');
        }
    }
    name.push_str(&keys::name(vk)?);
    Some(Input::Key(name))
}

/// The bindings in `controls.json`, as a profile named `name`.
pub fn read(text: &str, name: &str) -> Result<Read, String> {
    let root: Value = serde_json::from_str(text).map_err(|e| format!("controls.json: {e}"))?;
    let mut profile = Profile {
        name: name.to_string(),
        ..Default::default()
    };
    let mut skipped = Vec::new();
    for dev in devices(&root) {
        let mut id = None;
        let mut id_of = |p: &mut Profile| {
            id.get_or_insert_with(|| p.adopt(name_of(dev), usb_of(dev), instance_of(dev)))
                .clone()
        };
        for entry in list(dev, "raceCommandAxisList") {
            let axis = Axis::ALL
                .into_iter()
                .find(|a| axis_code(*a) == str_of(entry, "axisCode"));
            let index = int(entry, "axisIndex");
            if let Some(a) = axis
                && (0..8).contains(&index)
            {
                let device = id_of(&mut profile);
                profile.axes.insert(
                    a,
                    AxisInput {
                        device,
                        axis: index as u8,
                    },
                );
            }
        }
        for entry in list(dev, "raceCommandButtonList") {
            let c = str_of(entry, "instantActionCode");
            if c == NONE {
                continue;
            }
            let Some(a) = action_of(c) else {
                continue;
            };
            let device = id_of(&mut profile);
            match entry_input(entry, &device) {
                Some(input) => {
                    profile.buttons.insert(a, input);
                }
                None => skipped.push(Skipped {
                    what: a.id().into(),
                    why: "読めないボタン番号".into(),
                }),
            }
        }
    }
    let kb = root
        .get("keyboardSettings")
        .and_then(|k| k.get("raceCommandButtonList"))
        .and_then(Value::as_array);
    for entry in kb.into_iter().flatten() {
        let Some(a) = action_of(str_of(entry, "actionType")) else {
            continue;
        };
        if let Some(input) = key_input(entry) {
            profile.buttons.entry(a).or_insert(input);
        }
    }
    Ok(Read { profile, skipped })
}

fn devices(root: &Value) -> impl Iterator<Item = &Value> {
    root.get("commandDevices")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

fn list<'a>(dev: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    dev.get(key).and_then(Value::as_array).into_iter().flatten()
}

fn list_mut<'a>(dev: &'a mut Value, key: &str) -> Option<&'a mut Vec<Value>> {
    let obj = dev.as_object_mut()?;
    obj.entry(key)
        .or_insert_with(|| Value::Array(vec![]))
        .as_array_mut()
}

/// A device of the file in profile words.
fn dev_id(profile: &Profile, dev: &Value) -> String {
    profile
        .devices
        .iter()
        .find(|d| matches(d, dev))
        .map_or_else(|| slug(name_of(dev)), |d| d.id.clone())
}

fn matches(d: &vr_core::bind::Device, dev: &Value) -> bool {
    match (&d.instance, instance_of(dev)) {
        (Some(a), Some(b)) => a
            .trim_matches(['{', '}'])
            .eq_ignore_ascii_case(b.trim_matches(['{', '}'])),
        _ => d.matches(name_of(dev), usb_of(dev)),
    }
}

/// A new entry of `raceCommandButtonList` (none for a key: keys have a
/// list of their own).
fn button_entry(input: &Input, code_: &str) -> Option<Value> {
    let (button, pov, deg) = match input {
        Input::Button { button, .. } => (i64::from(*button) - 1, -1, 0),
        Input::Hat { hat, dir, .. } => (-1, i64::from(*hat) - 1, i64::from(dir.centidegrees())),
        Input::Key(_) => return None,
    };
    Some(json!({
        "buttonIndex": button,
        "powIndex": pov,
        "powValue": deg,
        "keyName": NONE,
        "gamepadButtonName": NONE,
        "instantActionCode": code_,
        "extendedActionCode": NONE,
        "extendedTime": 1,
        "pinkieInstanceActionCode": NONE,
        "pinkieExtendedActionCode": NONE,
    }))
}

/// Whether an entry still does anything.
fn in_use(entry: &Value) -> bool {
    [
        "instantActionCode",
        "extendedActionCode",
        "pinkieInstanceActionCode",
        "pinkieExtendedActionCode",
    ]
    .iter()
    .any(|k| str_of(entry, k) != NONE)
}

/// `controls.json` with the profile written in. Inputs the profile takes
/// are freed from what else had them.
pub fn apply(text: &str, profile: &Profile) -> Result<Applied, String> {
    let mut root: Value = serde_json::from_str(text).map_err(|e| format!("controls.json: {e}"))?;
    let mut changes = Vec::new();
    let mut skipped = Vec::new();
    let names: Vec<String> = devices(&root).map(|d| dev_id(profile, d)).collect();
    let Some(devs) = root.get_mut("commandDevices").and_then(Value::as_array_mut) else {
        return Err("controls.json に commandDevices が無い".into());
    };
    let index_of = |devs: &[Value], id: &str| -> Result<usize, String> {
        let d = profile
            .device(id)
            .ok_or_else(|| format!("デバイス `{id}` がプロファイルに無い"))?;
        devs.iter().position(|dev| matches(d, dev)).ok_or_else(|| {
            format!(
                "ACC がまだ {} を知らない（繋いだまま一度 ACC を起動する）",
                d.name
            )
        })
    };

    for (a, input) in &profile.axes {
        let k = match index_of(devs, &input.device) {
            Ok(k) => k,
            Err(why) => {
                skipped.push(Skipped {
                    what: a.id().into(),
                    why,
                });
                continue;
            }
        };
        let c = axis_code(*a);
        let target = i64::from(input.axis);
        // Where it is now, and its range to keep.
        let mut from = None;
        let mut range = (json!(1), json!(-1));
        for (i, dev) in devs.iter_mut().enumerate() {
            let Some(l) = list_mut(dev, "raceCommandAxisList") else {
                continue;
            };
            l.retain(|e| {
                if str_of(e, "axisCode") != c {
                    return true;
                }
                if i == k && int(e, "axisIndex") == target {
                    from = Some(input.to_string());
                    return true;
                }
                if from.is_none() {
                    let idx = usize::try_from(int(e, "axisIndex")).unwrap_or(9);
                    from = vr_core::bind::AXIS_NAMES
                        .get(idx)
                        .map(|n| format!("{}:{n}", names[i]));
                }
                range = (
                    e.get("minRange").cloned().unwrap_or(json!(1)),
                    e.get("maxRange").cloned().unwrap_or(json!(-1)),
                );
                false
            });
        }
        if from.as_deref() == Some(&input.to_string()) {
            continue;
        }
        if let Some(l) = list_mut(&mut devs[k], "raceCommandAxisList") {
            l.push(json!({
                "axisIndex": target,
                "axisCode": c,
                "minRange": range.0,
                "maxRange": range.1,
                "isCombined": false,
            }));
        }
        changes.push(Change {
            what: a.id().into(),
            from,
            to: Some(input.to_string()),
        });
    }

    let mut keyboard: Vec<(Action, Input)> = Vec::new();
    for (a, input) in &profile.buttons {
        let Some(c) = code(*a) else {
            skipped.push(Skipped {
                what: a.id().into(),
                why: NOT_IN_GAME.into(),
            });
            continue;
        };
        if let Input::Key(_) = input {
            keyboard.push((*a, input.clone()));
            continue;
        }
        let k = match index_of(devs, input.device().unwrap_or("")) {
            Ok(k) => k,
            Err(why) => {
                skipped.push(Skipped {
                    what: a.id().into(),
                    why,
                });
                continue;
            }
        };
        let want = input.to_string();
        // The action leaves every other input it had.
        let mut olds = Vec::new();
        let mut already = false;
        for (i, dev) in devs.iter_mut().enumerate() {
            let Some(l) = list_mut(dev, "raceCommandButtonList") else {
                continue;
            };
            for e in l.iter_mut() {
                if str_of(e, "instantActionCode") != c {
                    continue;
                }
                let at = entry_input(e, &names[i]).map(|x| x.to_string());
                if i == k && at.as_deref() == Some(&want) {
                    already = true;
                } else {
                    e["instantActionCode"] = json!(NONE);
                    olds.push(at);
                }
            }
            l.retain(in_use);
        }
        if !already {
            let l = list_mut(&mut devs[k], "raceCommandButtonList").expect("a device is an object");
            match l.iter_mut().find(|e| {
                entry_input(e, &names[k]).map(|x| x.to_string()).as_deref() == Some(&want)
            }) {
                Some(e) => {
                    let had = str_of(e, "instantActionCode").to_string();
                    if had != NONE {
                        changes.push(Change {
                            what: action_of(&had).map_or(had.clone(), |x| x.id().to_string()),
                            from: Some(want.clone()),
                            to: None,
                        });
                    }
                    e["instantActionCode"] = json!(c);
                }
                None => l.extend(button_entry(input, c)),
            }
        }
        let mut olds = olds.into_iter();
        if !already {
            changes.push(Change {
                what: a.id().into(),
                from: olds.next().flatten(),
                to: Some(want),
            });
        }
        for old in olds {
            changes.push(Change {
                what: a.id().into(),
                from: old,
                to: None,
            });
        }
    }

    if !keyboard.is_empty() {
        let kb = root
            .as_object_mut()
            .expect("checked above")
            .entry("keyboardSettings")
            .or_insert_with(|| json!({}));
        let Some(l) = list_mut(kb, "raceCommandButtonList") else {
            return Err("keyboardSettings が object でない".into());
        };
        for (a, input) in keyboard {
            let c = code(a).expect("filtered above");
            let Input::Key(k) = &input else { continue };
            let chord = match keys::parse(k) {
                Ok(ch) => ch,
                Err(e) => {
                    skipped.push(Skipped {
                        what: a.id().into(),
                        why: e.to_string(),
                    });
                    continue;
                }
            };
            let Some(name) = unreal_key(chord.key) else {
                skipped.push(Skipped {
                    what: a.id().into(),
                    why: format!("ACC に書けないキー {k}"),
                });
                continue;
            };
            let entry = json!({
                "actionType": c,
                "key": {
                    "key": name,
                    "bShift": chord.mods.contains(&SHIFT),
                    "bCtrl": chord.mods.contains(&CTRL),
                    "bAlt": chord.mods.contains(&ALT),
                    "bCmd": false,
                },
            });
            let at = l.iter().position(|e| str_of(e, "actionType") == c);
            let from = at.and_then(|i| key_input(&l[i])).map(|x| x.to_string());
            if from.as_deref() == Some(&input.to_string()) {
                continue;
            }
            match at {
                Some(i) => l[i] = entry,
                None => l.push(entry),
            }
            changes.push(Change {
                what: a.id().into(),
                from,
                to: Some(input.to_string()),
            });
        }
    }

    let mut out = Vec::new();
    let fmt = serde_json::ser::PrettyFormatter::with_indent(b"\t");
    let mut ser = serde_json::Serializer::with_formatter(&mut out, fmt);
    root.serialize(&mut ser).map_err(|e| e.to_string())?;
    let mut text_out = String::from_utf8(out).map_err(|e| e.to_string())?;
    if text.contains("\r\n") {
        text_out = text_out.replace('\n', "\r\n");
    }
    Ok(Applied {
        text: text_out,
        changes,
        skipped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use vr_core::bind::Device;

    /// An entry as ACC writes one.
    fn entry(button: i64, pov: i64, deg: i64, code: &str) -> Value {
        json!({
            "buttonIndex": button, "powIndex": pov, "powValue": deg,
            "keyName": "None", "gamepadButtonName": "None",
            "instantActionCode": code, "extendedActionCode": "None", "extendedTime": 1,
            "pinkieInstanceActionCode": "None", "pinkieExtendedActionCode": "None"
        })
    }

    fn file() -> String {
        json!({
            "version": 0,
            "commandDevices": [
                {
                    "productName": "Simucube 2 Pro",
                    "productId": "224401104-0-0-00807368867368",
                    "instanceGuid": "{23AE8D30-908A-11EA-8002-444553540000}",
                    "raceCommandButtonList": [
                        entry(4, -1, 0, "GearUp"),
                        entry(5, -1, 0, "GearDown"),
                        {
                            "buttonIndex": 9, "powIndex": -1, "powValue": 0,
                            "instantActionCode": "IncreaseTC",
                            "extendedActionCode": "SaveHighlightOnDisk",
                            "pinkieInstanceActionCode": "None",
                            "pinkieExtendedActionCode": "None"
                        },
                        entry(-1, 0, 0, "IncreaseBrakeBias"),
                        {"buttonIndex": 11, "instantActionCode": "Pause"},
                    ],
                    "raceCommandAxisList": [
                        {"axisIndex": 0, "axisCode": "Steer", "minRange": 1, "maxRange": -1, "isCombined": false}
                    ],
                    "forceFeedbackGain": 0.30000001192092896
                },
                {
                    "productName": "DSD P-Series Controller",
                    "productId": "2319254744-0-0-00807368867368",
                    "instanceGuid": "{4632D8D0-FE8E-11EA-8001-444553540000}",
                    "raceCommandButtonList": [
                        entry(19, -1, 0, "PitLimiter"),
                        entry(6, -1, 0, "IncreaseTC"),
                        entry(7, -1, 0, "CycleCamera"),
                    ],
                    "raceCommandAxisList": [
                        {"axisIndex": 1, "axisCode": "Brake", "minRange": 1, "maxRange": 0.6, "isCombined": false}
                    ]
                }
            ],
            "keyboardSettings": {
                "raceCommandButtonList": [
                    {"actionType": "Starter", "key": {"key": "S", "bShift": false, "bCtrl": false, "bAlt": false, "bCmd": false}},
                    {"actionType": "IncreaseABS", "key": {"key": "A", "bShift": true, "bCtrl": false, "bAlt": false, "bCmd": false}}
                ]
            }
        })
        .to_string()
    }

    fn wheel() -> Device {
        Device {
            id: "wheel".into(),
            name: "Simucube 2 Pro".into(),
            usb: None,
            instance: None,
        }
    }

    fn dsd() -> Device {
        Device {
            id: "box".into(),
            name: "DSD".into(),
            usb: Some(Usb::from_data1(2319254744)),
            instance: None,
        }
    }

    #[test]
    fn the_file_reads_as_a_profile() {
        let r = read(&file(), "GT3").unwrap();
        let p = r.profile;
        assert_eq!(
            serde_json::to_string(&p.devices).unwrap(),
            r#"[{"id":"simucube-2-pro","name":"Simucube 2 Pro","usb":"16D0:0D60","instance":"{23AE8D30-908A-11EA-8002-444553540000}"},{"id":"dsd-p-series-controller","name":"DSD P-Series Controller","usb":"04D8:8A3D","instance":"{4632D8D0-FE8E-11EA-8001-444553540000}"}]"#
        );
        assert_eq!(
            serde_json::to_string(&p.buttons).unwrap(),
            r#"{"gear_up":"simucube-2-pro:5","gear_down":"simucube-2-pro:6","tc_up":"dsd-p-series-controller:7","abs_up":"key:Shift+A","bias_front":"simucube-2-pro:hat1:up","pit_limiter":"dsd-p-series-controller:20","starter":"key:S","camera":"dsd-p-series-controller:8","pause":"simucube-2-pro:12"}"#
        );
        assert_eq!(
            serde_json::to_string(&p.axes).unwrap(),
            r#"{"steer":"simucube-2-pro:x","brake":"dsd-p-series-controller:y"}"#
        );
        assert!(r.skipped.is_empty());
        assert_eq!(p.name, "GT3");
        assert!(read("{", "x").is_err());
    }

    #[test]
    fn a_profile_goes_in_and_the_inputs_it_takes_are_freed() {
        let mut p = Profile {
            name: "GT3".into(),
            devices: vec![wheel(), dsd()],
            ..Default::default()
        };
        p.buttons.insert(Action::GearUp, "wheel:5".parse().unwrap()); // as is
        p.buttons.insert(Action::TcUp, "wheel:8".parse().unwrap()); // moves from two places
        p.buttons.insert(Action::AbsUp, "box:8".parse().unwrap()); // takes the camera's button
        p.buttons
            .insert(Action::Wipers, "wheel:hat1:down".parse().unwrap());
        p.buttons
            .insert(Action::Starter, "key:Ctrl+F5".parse().unwrap());
        p.buttons.insert(Action::Horn, "wheel:1".parse().unwrap());
        p.axes.insert(Axis::Brake, "wheel:y".parse().unwrap());
        p.axes.insert(Axis::Steer, "wheel:x".parse().unwrap());
        let out = apply(&file(), &p).unwrap();
        let got: Vec<(String, Option<String>, Option<String>)> = out
            .changes
            .iter()
            .map(|c| (c.what.clone(), c.from.clone(), c.to.clone()))
            .collect();
        assert_eq!(
            got,
            vec![
                ("brake".into(), Some("box:y".into()), Some("wheel:y".into())),
                (
                    "tc_up".into(),
                    Some("wheel:10".into()),
                    Some("wheel:8".into())
                ),
                ("tc_up".into(), Some("box:7".into()), None),
                ("camera".into(), Some("box:8".into()), None),
                ("abs_up".into(), None, Some("box:8".into())),
                ("wipers".into(), None, Some("wheel:hat1:down".into())),
                (
                    "starter".into(),
                    Some("key:S".into()),
                    Some("key:Ctrl+F5".into())
                ),
            ]
        );
        assert_eq!(
            out.skipped,
            vec![Skipped {
                what: "horn".into(),
                why: NOT_IN_GAME.into()
            }]
        );
        let back = read(&out.text, "x").unwrap().profile;
        let b = |a| back.buttons.get(&a).map(|i| i.to_string());
        assert_eq!(b(Action::TcUp).as_deref(), Some("simucube-2-pro:8"));
        assert_eq!(
            b(Action::AbsUp).as_deref(),
            Some("dsd-p-series-controller:8")
        );
        assert_eq!(b(Action::Camera), None);
        assert_eq!(
            b(Action::Wipers).as_deref(),
            Some("simucube-2-pro:hat1:down")
        );
        assert_eq!(b(Action::Starter).as_deref(), Some("key:Ctrl+F5"));
        assert_eq!(
            b(Action::AbsUp).as_deref(),
            Some("dsd-p-series-controller:8")
        );
        assert_eq!(back.axes[&Axis::Brake].to_string(), "simucube-2-pro:y");
        // An entry that does nothing any more is dropped; one with another
        // use stays.
        let root: Value = serde_json::from_str(&out.text).unwrap();
        let on_box: Vec<(i64, &str)> = list(&root["commandDevices"][1], "raceCommandButtonList")
            .map(|e| (int(e, "buttonIndex"), str_of(e, "instantActionCode")))
            .collect();
        assert_eq!(on_box, vec![(19, "PitLimiter"), (7, "IncreaseABS")]);
        let on_wheel: Vec<(i64, i64, &str)> =
            list(&root["commandDevices"][0], "raceCommandButtonList")
                .map(|e| {
                    (
                        int(e, "buttonIndex"),
                        int(e, "powIndex"),
                        str_of(e, "instantActionCode"),
                    )
                })
                .collect();
        assert_eq!(
            on_wheel,
            vec![
                (4, -1, "GearUp"),
                (5, -1, "GearDown"),
                (9, -1, "None"),
                (-1, 0, "IncreaseBrakeBias"),
                (11, -1, "Pause"),
                (7, -1, "IncreaseTC"),
                (-1, 0, "CycleWiper"),
            ]
        );
        assert_eq!(
            root["commandDevices"][0]["raceCommandButtonList"][6]["powValue"],
            18000
        );
        // The brake keeps its range; the extended action of TC's old button
        // keeps its entry; floats stay exact.
        assert!(out.text.contains("\"maxRange\": 0.6"), "{}", out.text);
        assert!(out.text.contains("SaveHighlightOnDisk"));
        assert!(out.text.contains("0.30000001192092896"));
        assert!(out.text.contains("\n\t\"commandDevices\""));
        // Again: nothing to do.
        let again = apply(&out.text, &p).unwrap();
        assert!(again.changes.is_empty(), "{:?}", again.changes);
    }

    #[test]
    fn a_device_acc_never_saw_is_said_so() {
        let mut p = Profile {
            devices: vec![Device {
                id: "new".into(),
                name: "New Wheel".into(),
                usb: Some(Usb { vid: 1, pid: 2 }),
                instance: None,
            }],
            ..Default::default()
        };
        p.buttons.insert(Action::GearUp, "new:1".parse().unwrap());
        p.axes.insert(Axis::Steer, "new:x".parse().unwrap());
        p.buttons
            .insert(Action::GearDown, "ghost:1".parse().unwrap());
        let out = apply(&file(), &p).unwrap();
        assert!(out.changes.is_empty());
        let why: Vec<&str> = out.skipped.iter().map(|s| s.why.as_str()).collect();
        assert_eq!(
            why,
            vec![
                "ACC がまだ New Wheel を知らない（繋いだまま一度 ACC を起動する）",
                "ACC がまだ New Wheel を知らない（繋いだまま一度 ACC を起動する）",
                "デバイス `ghost` がプロファイルに無い",
            ]
        );
        assert!(apply("{}", &p).is_err());
        assert!(apply("[", &p).is_err());
    }

    #[test]
    fn devices_match_by_instance_first() {
        let d = Device {
            id: "w".into(),
            name: "Other name".into(),
            usb: None,
            instance: Some("23ae8d30-908a-11ea-8002-444553540000".into()),
        };
        let root: Value = serde_json::from_str(&file()).unwrap();
        let devs: Vec<&Value> = devices(&root).collect();
        assert!(matches(&d, devs[0]));
        assert!(!matches(&d, devs[1]));
    }

    #[test]
    fn every_action_acc_has_its_code() {
        let got: Vec<(&str, &str)> = Action::ALL
            .into_iter()
            .filter_map(|a| code(a).map(|c| (a.id(), c)))
            .collect();
        assert_eq!(
            got,
            vec![
                ("gear_up", "GearUp"),
                ("gear_down", "GearDown"),
                ("tc_up", "IncreaseTC"),
                ("tc_down", "DecreaseTC"),
                ("tc_cut_up", "IncreaseTCCut"),
                ("tc_cut_down", "DecreaseTCCut"),
                ("abs_up", "IncreaseABS"),
                ("abs_down", "DecreaseABS"),
                ("bias_front", "IncreaseBrakeBias"),
                ("bias_rear", "DecreaseBrakeBias"),
                ("engine_map_up", "IncreaseEngineMap"),
                ("engine_map_down", "DecreaseEngineMap"),
                ("pit_limiter", "PitLimiter"),
                ("ignition", "IgnitionSequenceOn"),
                ("starter", "Starter"),
                ("headlights", "CycleCarLightStages"),
                ("flash_lights", "EnableFlashingLights"),
                ("rain_light", "EnableRainLights"),
                ("wipers", "CycleWiper"),
                ("indicator_left", "LeftDirectionalLight"),
                ("indicator_right", "RightDirectionalLight"),
                ("look_left", "LookLeft"),
                ("look_right", "LookRight"),
                ("camera", "CycleCamera"),
                ("mfd_next", "CycleHudMfd"),
                ("mfd_prev", "CycleHudMfdPrevious"),
                ("display_up", "DisplayPageUp"),
                ("display_down", "DisplayPageDown"),
                ("pause", "Pause"),
            ]
        );
        assert_eq!(button_entry(&Input::Key("F5".into()), "Pause"), None);
    }

    #[test]
    fn keys_go_by_unreal_names() {
        for vk in 0..=0xFFu16 {
            if let Some(n) = unreal_key(vk) {
                assert_eq!(vk_of_unreal(&n), Some(vk), "{n}");
                assert!(keys::name(vk).is_some(), "{n}");
            }
        }
        assert_eq!(unreal_key(0x31).as_deref(), Some("One"));
        assert_eq!(unreal_key(0x61).as_deref(), Some("NumPadOne"));
        assert_eq!(unreal_key(0x7B).as_deref(), Some("F12"));
        assert_eq!(unreal_key(0x7C), None);
        assert_eq!(unreal_key(0x20).as_deref(), Some("SpaceBar"));
        // Letters, digits, numpad digits, F1-F12 and 30 named ones.
        assert_eq!(
            (0..=0xFFu16).filter_map(unreal_key).count(),
            26 + 10 + 10 + 12 + 30
        );
        let mut p = Profile::default();
        p.buttons.insert(Action::Pause, "key:F13".parse().unwrap());
        let out = apply(&file(), &p).unwrap();
        assert_eq!(out.skipped[0].why, "ACC に書けないキー F13");
    }

    #[test]
    fn crlf_files_stay_crlf() {
        let text = file().replace(',', ",\r\n");
        let out = apply(&text, &Profile::default()).unwrap();
        assert!(out.text.contains("\r\n\t\"commandDevices\""));
        assert!(!out.text.replace("\r\n", "").contains('\n'));
    }

    #[test]
    fn the_file_is_under_documents() {
        assert_eq!(
            controls_path(Path::new("D")),
            Path::new("D")
                .join("Assetto Corsa Competizione")
                .join("Config")
                .join("controls.json")
        );
    }
}
