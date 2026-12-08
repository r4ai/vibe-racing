//! Commands to iRacing through its broadcast messages: the pit crew's list
//! (fuel, tyres and pressures, fast repair, tear-off), chat macros and the
//! game's own telemetry recording. In-car settings are not among them: the
//! server turns those into the driver's key bindings. Setups are files in the
//! car's folder under `Documents/iRacing/setups`, which the garage offers.

use std::path::{Path, PathBuf};

use vr_core::{Command, ControlError, Controller, Corner, Outcome, SetupPlace};

/// One broadcast message: `msg` and `var1` go in the low and high halves of
/// the first parameter, `var2` is the second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Broadcast {
    pub msg: u16,
    pub var1: u16,
    pub var2: i32,
}

impl Broadcast {
    /// The first parameter of the window message (`MAKELONG(msg, var1)`).
    pub fn wparam(self) -> u32 {
        u32::from(self.msg) | (u32::from(self.var1) << 16)
    }
}

// irsdk_BroadcastMsg
const CHAT: u16 = 8;
const PIT: u16 = 9;
const TELEM: u16 = 10;

// irsdk_PitCommandMode
const PIT_CLEAR: u16 = 0;
const PIT_WS: u16 = 1;
const PIT_FUEL: u16 = 2;
const PIT_LF: u16 = 3;
const PIT_RF: u16 = 4;
const PIT_LR: u16 = 5;
const PIT_RR: u16 = 6;
const PIT_CLEAR_TIRES: u16 = 7;
const PIT_FR: u16 = 8;
const PIT_CLEAR_WS: u16 = 9;
const PIT_CLEAR_FR: u16 = 10;
const PIT_CLEAR_FUEL: u16 = 11;
const PIT_TC: u16 = 12;

/// The most fuel a request may name: no car carries more.
const MAX_FUEL_L: f64 = 500.0;

fn pit(var1: u16, var2: i32) -> Broadcast {
    Broadcast {
        msg: PIT,
        var1,
        var2,
    }
}

/// A command as iRacing takes it: litres and kPa are whole numbers.
pub fn as_sent(cmd: &Command) -> Command {
    match cmd {
        Command::PitFuel { litres: Some(l) } => Command::PitFuel {
            litres: Some(l.round()),
        },
        Command::PitTyres {
            corners,
            kpa: Some(k),
        } => Command::PitTyres {
            corners: corners.clone(),
            kpa: Some(k.round()),
        },
        other => other.clone(),
    }
}

/// The messages that give a command, or why it cannot be given.
pub fn encode(cmd: &Command) -> Result<Vec<Broadcast>, ControlError> {
    let invalid = |s: &str| Err(ControlError::Invalid(s.to_string()));
    Ok(match cmd {
        Command::PitFuel { litres } => {
            let l = litres.unwrap_or(0.0);
            if !(0.0..=MAX_FUEL_L).contains(&l) {
                return invalid("fuel must be 0-500 litres");
            }
            vec![pit(PIT_FUEL, l.round() as i32)]
        }
        Command::PitNoFuel => vec![pit(PIT_CLEAR_FUEL, 0)],
        Command::PitTyres { corners, kpa } => {
            if corners.is_empty() {
                return invalid("name the tyres to change");
            }
            let kpa = kpa.unwrap_or(0.0);
            if !(0.0..=1000.0).contains(&kpa) {
                return invalid("pressure must be 0-1000 kPa");
            }
            corners
                .iter()
                .map(|c| {
                    let var1 = match c {
                        Corner::Lf => PIT_LF,
                        Corner::Rf => PIT_RF,
                        Corner::Lr => PIT_LR,
                        Corner::Rr => PIT_RR,
                    };
                    pit(var1, kpa.round() as i32)
                })
                .collect()
        }
        Command::PitNoTyres => vec![pit(PIT_CLEAR_TIRES, 0)],
        Command::PitCompound { compound } => match compound.trim().parse::<i32>() {
            Ok(i) if (0..16).contains(&i) => vec![pit(PIT_TC, i)],
            _ => return invalid("iRacing names compounds by number: 0, 1, 2..."),
        },
        Command::PitFastRepair { on } => vec![pit(if *on { PIT_FR } else { PIT_CLEAR_FR }, 0)],
        Command::PitTearoff { on } => vec![pit(if *on { PIT_WS } else { PIT_CLEAR_WS }, 0)],
        Command::PitClear => vec![pit(PIT_CLEAR, 0)],
        Command::ChatMacro { number } if (1..=15).contains(number) => vec![Broadcast {
            msg: CHAT,
            var1: 0,
            var2: i32::from(*number),
        }],
        Command::ChatMacro { .. } => return invalid("chat macros are numbered 1-15"),
        Command::Record { on } => vec![Broadcast {
            msg: TELEM,
            var1: u16::from(*on),
            var2: 0,
        }],
        Command::Chat { .. } | Command::Adjust { .. } | Command::SetupInstall { .. } => {
            return Err(ControlError::Unsupported("iRacing's SDK".into()));
        }
    })
}

/// Sends iRacing's broadcast messages.
pub struct IracingController {
    send: Box<dyn FnMut(Broadcast) -> Result<(), ControlError> + Send>,
}

impl IracingController {
    /// Talks to the game running on this computer.
    pub fn new() -> Self {
        Self::with(Box::new(post))
    }

    /// Talks through `send` instead (tests).
    pub fn with(send: Box<dyn FnMut(Broadcast) -> Result<(), ControlError> + Send>) -> Self {
        Self { send }
    }
}

impl Default for IracingController {
    fn default() -> Self {
        Self::new()
    }
}

impl Controller for IracingController {
    fn game(&self) -> &str {
        "iracing"
    }

    fn supports(&self, cmd: &Command) -> bool {
        !matches!(
            cmd,
            Command::Chat { .. } | Command::Adjust { .. } | Command::SetupInstall { .. }
        )
    }

    fn setup_place(&self, info: Option<&serde_json::Value>) -> Option<SetupPlace> {
        setup_place_in(&documents()?, info?)
    }

    fn keeps_setups(&self) -> bool {
        true
    }

    fn as_sent(&self, cmd: &Command) -> Command {
        as_sent(cmd)
    }

    fn send(&mut self, cmd: &Command) -> Result<Outcome, ControlError> {
        for b in encode(cmd)? {
            (self.send)(b)?;
        }
        Ok(Outcome {
            sent: true,
            detail: cmd.describe(),
        })
    }
}

/// iRacing's folder among the driver's documents: `VR_IRACING_DIR`, else
/// `Documents/iRacing` (or OneDrive's) in the driver's home.
fn documents() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from);
    documents_in(std::env::var_os("VR_IRACING_DIR"), home)
}

/// `documents` from the values it reads.
fn documents_in(set: Option<std::ffi::OsString>, home: Option<PathBuf>) -> Option<PathBuf> {
    if let Some(d) = set.filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(d));
    }
    let home = home?;
    let tries = [
        home.join("Documents").join("iRacing"),
        home.join("OneDrive").join("Documents").join("iRacing"),
    ];
    tries
        .iter()
        .find(|d| d.is_dir())
        .cloned()
        .or_else(|| tries.into_iter().next())
}

/// The setups of the driver's car under iRacing's folder `docs`: the car's
/// `CarPath` in the session info names its folder.
pub fn setup_place_in(docs: &Path, info: &serde_json::Value) -> Option<SetupPlace> {
    let d = info.get("DriverInfo")?;
    let me = d.get("DriverCarIdx")?.as_i64()?;
    let car = d
        .get("Drivers")?
        .as_array()?
        .iter()
        .find(|c| c.get("CarIdx").and_then(|i| i.as_i64()) == Some(me))?
        .get("CarPath")?
        .as_str()?
        .trim();
    // A folder name, not a way out of the setups folder.
    if car.is_empty() || car.contains(['/', '\\']) || car.starts_with('.') {
        return None;
    }
    Some(SetupPlace {
        dir: docs.join("setups").join(car),
        extension: "sto".into(),
        loaded: d
            .get("DriverSetupName")
            .and_then(|n| n.as_str())
            .map(str::to_string)
            .filter(|n| !n.is_empty()),
    })
}

#[cfg(windows)]
fn post(b: Broadcast) -> Result<(), ControlError> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        HWND_BROADCAST, RegisterWindowMessageW, SendNotifyMessageW,
    };
    let name: Vec<u16> = "IRSDK_BROADCASTMSG\0".encode_utf16().collect();
    // SAFETY: a NUL-terminated wide string that outlives the call.
    let id = unsafe { RegisterWindowMessageW(name.as_ptr()) };
    if id == 0 {
        return Err(ControlError::Failed("RegisterWindowMessage failed".into()));
    }
    // SAFETY: plain values; the broadcast handle needs no window of ours.
    let ok =
        unsafe { SendNotifyMessageW(HWND_BROADCAST, id, b.wparam() as usize, b.var2 as isize) };
    if ok == 0 {
        return Err(ControlError::Failed("SendNotifyMessage failed".into()));
    }
    Ok(())
}

#[cfg(not(windows))]
fn post(_: Broadcast) -> Result<(), ControlError> {
    Err(ControlError::Unsupported(
        "iRacing commands off Windows".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn litres_and_kpa_are_sent_whole() {
        assert_eq!(
            as_sent(&Command::PitFuel { litres: Some(32.6) }),
            Command::PitFuel { litres: Some(33.0) }
        );
        assert_eq!(
            as_sent(&Command::PitFuel { litres: None }),
            Command::PitFuel { litres: None }
        );
        let tyres = |kpa| Command::PitTyres {
            corners: vec![Corner::Lf],
            kpa,
        };
        assert_eq!(as_sent(&tyres(Some(165.4))), tyres(Some(165.0)));
        assert_eq!(as_sent(&tyres(None)), tyres(None));
        assert_eq!(as_sent(&Command::PitClear), Command::PitClear);
        let c = IracingController::with(Box::new(|_| Ok(())));
        assert_eq!(c.as_sent(&tyres(Some(165.5))), tyres(Some(166.0)));
    }

    #[test]
    fn pit_requests_become_broadcast_messages() {
        assert_eq!(
            encode(&Command::PitFuel { litres: Some(32.6) }).unwrap(),
            vec![Broadcast {
                msg: 9,
                var1: 2,
                var2: 33
            }]
        );
        assert_eq!(
            encode(&Command::PitFuel { litres: None }).unwrap(),
            vec![Broadcast {
                msg: 9,
                var1: 2,
                var2: 0
            }]
        );
        assert_eq!(encode(&Command::PitNoFuel).unwrap()[0].var1, 11);
        assert_eq!(
            encode(&Command::PitTyres {
                corners: vec![Corner::Lf, Corner::Rr],
                kpa: Some(165.4)
            })
            .unwrap(),
            vec![
                Broadcast {
                    msg: 9,
                    var1: 3,
                    var2: 165
                },
                Broadcast {
                    msg: 9,
                    var1: 6,
                    var2: 165
                }
            ]
        );
        assert_eq!(
            encode(&Command::PitTyres {
                corners: vec![Corner::Rf, Corner::Lr],
                kpa: None
            })
            .unwrap(),
            vec![
                Broadcast {
                    msg: 9,
                    var1: 4,
                    var2: 0
                },
                Broadcast {
                    msg: 9,
                    var1: 5,
                    var2: 0
                }
            ]
        );
        assert_eq!(encode(&Command::PitNoTyres).unwrap()[0].var1, 7);
        assert_eq!(
            encode(&Command::PitCompound {
                compound: " 2".into()
            })
            .unwrap(),
            vec![Broadcast {
                msg: 9,
                var1: 12,
                var2: 2
            }]
        );
        assert_eq!(
            encode(&Command::PitFastRepair { on: true }).unwrap()[0].var1,
            8
        );
        assert_eq!(
            encode(&Command::PitFastRepair { on: false }).unwrap()[0].var1,
            10
        );
        assert_eq!(
            encode(&Command::PitTearoff { on: true }).unwrap()[0].var1,
            1
        );
        assert_eq!(
            encode(&Command::PitTearoff { on: false }).unwrap()[0].var1,
            9
        );
        assert_eq!(
            encode(&Command::PitClear).unwrap()[0],
            Broadcast {
                msg: 9,
                var1: 0,
                var2: 0
            }
        );
        assert_eq!(
            encode(&Command::ChatMacro { number: 15 }).unwrap(),
            vec![Broadcast {
                msg: 8,
                var1: 0,
                var2: 15
            }]
        );
        assert_eq!(
            encode(&Command::Record { on: true }).unwrap(),
            vec![Broadcast {
                msg: 10,
                var1: 1,
                var2: 0
            }]
        );
        assert_eq!(encode(&Command::Record { on: false }).unwrap()[0].var1, 0);
    }

    #[test]
    fn requests_out_of_range_are_refused_before_sending() {
        for bad in [
            Command::PitFuel { litres: Some(-1.0) },
            Command::PitFuel {
                litres: Some(500.5),
            },
            Command::PitTyres {
                corners: vec![],
                kpa: None,
            },
            Command::PitTyres {
                corners: vec![Corner::Lf],
                kpa: Some(1000.5),
            },
            Command::PitTyres {
                corners: vec![Corner::Lf],
                kpa: Some(-0.5),
            },
            Command::PitCompound {
                compound: "soft".into(),
            },
            Command::PitCompound {
                compound: "16".into(),
            },
            Command::ChatMacro { number: 0 },
            Command::ChatMacro { number: 16 },
        ] {
            assert!(
                matches!(encode(&bad), Err(ControlError::Invalid(_))),
                "{bad:?}"
            );
        }
        assert_eq!(
            encode(&Command::PitFuel {
                litres: Some(500.0)
            })
            .unwrap()[0]
                .var2,
            500
        );
        assert_eq!(
            encode(&Command::ChatMacro { number: 1 }).unwrap()[0].var2,
            1
        );
        assert!(matches!(
            encode(&Command::Adjust {
                id: "brake_bias".into(),
                value: 55.0
            }),
            Err(ControlError::Unsupported(_))
        ));
    }

    #[test]
    fn the_first_parameter_packs_message_and_mode() {
        assert_eq!(
            Broadcast {
                msg: 9,
                var1: 2,
                var2: 0
            }
            .wparam(),
            0x0002_0009
        );
        assert_eq!(
            Broadcast {
                msg: 0xffff,
                var1: 0xffff,
                var2: 0
            }
            .wparam(),
            0xffff_ffff
        );
    }

    #[test]
    fn the_controller_sends_every_message_and_says_what_it_did() {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let s = sent.clone();
        let mut c = IracingController::with(Box::new(move |b| {
            s.lock().unwrap().push(b);
            Ok(())
        }));
        let out = c
            .send(&Command::PitTyres {
                corners: Corner::ALL.to_vec(),
                kpa: Some(170.0),
            })
            .unwrap();
        assert_eq!(out.detail, "change LF RF LR RR at 170 kPa");
        assert_eq!(sent.lock().unwrap().len(), 4);
        assert!(c.supports(&Command::PitClear));
        assert!(!c.supports(&Command::Adjust {
            id: "abs".into(),
            value: 1.0
        }));
        assert_eq!(c.game(), "iracing");
        assert!(c.send(&Command::Chat { text: "hi".into() }).is_err());
    }

    #[test]
    fn the_setups_are_in_the_folder_of_the_car_driven() {
        let info = serde_json::json!({"DriverInfo": {
            "DriverCarIdx": 1,
            "DriverSetupName": "wet: v2 #3.sto",
            "Drivers": [
                {"CarIdx": 0, "CarPath": "porsche992cup"},
                {"CarIdx": 1, "CarPath": "mx5 mx52016"},
            ],
        }});
        let docs = Path::new("/docs/iRacing");
        assert_eq!(
            setup_place_in(docs, &info),
            Some(SetupPlace {
                dir: docs.join("setups").join("mx5 mx52016"),
                extension: "sto".into(),
                loaded: Some("wet: v2 #3.sto".into()),
            })
        );
        let c = IracingController::with(Box::new(|_| Ok(())));
        assert!(!c.supports(&Command::SetupInstall {
            from: "a.sto".into(),
            name: None
        }));
        assert_eq!(c.setup_place(None), None);
        assert!(c.keeps_setups());
        // With the session's info, under the driver's documents, read from
        // this machine's environment.
        let home = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from);
        let here = documents_in(std::env::var_os("VR_IRACING_DIR"), home);
        assert_eq!(documents(), here);
        let place = c.setup_place(Some(&info));
        assert_eq!(
            place.map(|p| p.dir),
            here.map(|d| d.join("setups").join("mx5 mx52016"))
        );
        for bad in ["", "../x", "a/b", ".hidden"] {
            let mut i = info.clone();
            i["DriverInfo"]["Drivers"][1]["CarPath"] = bad.into();
            assert_eq!(setup_place_in(docs, &i), None, "{bad:?}");
        }
        let mut i = info.clone();
        i["DriverInfo"]["DriverSetupName"] = "".into();
        assert_eq!(setup_place_in(docs, &i).unwrap().loaded, None);
        let mut i = info;
        i["DriverInfo"]["DriverCarIdx"] = 7.into();
        assert_eq!(setup_place_in(docs, &i), None, "no such car");
    }

    #[test]
    fn the_documents_are_where_set_else_in_the_home_or_onedrive() {
        use std::ffi::OsString;
        let home = tempfile::tempdir().unwrap();
        let h = home.path().to_path_buf();
        assert_eq!(
            documents_in(Some(OsString::from("/ir")), Some(h.clone())),
            Some(PathBuf::from("/ir"))
        );
        // Neither there: the usual place.
        let usual = h.join("Documents").join("iRacing");
        assert_eq!(
            documents_in(Some(OsString::new()), Some(h.clone())),
            Some(usual.clone())
        );
        let onedrive = h.join("OneDrive").join("Documents").join("iRacing");
        std::fs::create_dir_all(&onedrive).unwrap();
        assert_eq!(documents_in(None, Some(h.clone())), Some(onedrive));
        std::fs::create_dir_all(&usual).unwrap();
        assert_eq!(documents_in(None, Some(h)), Some(usual));
        assert_eq!(documents_in(None, None), None);
    }
}
