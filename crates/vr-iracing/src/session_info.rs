//! iRacing "session info" YAML.
//!
//! iRacing emits YAML that is not always valid: free-text values such as
//! driver and team names are written unquoted, so a name containing `: `,
//! ` #`, or starting with `*`, `&`, `@` … breaks a strict parser. We quote
//! those values before parsing, then read only the fields we need from a
//! generic [`serde_yaml::Value`] so schema drift between sim versions does not
//! break us.

use serde_yaml::Value;
use vr_core::{SessionKind, Setup, SetupItem};

/// Keys whose values are free text typed by users or content authors.
const FREE_TEXT_KEYS: &[&str] = &[
    "UserName",
    "TeamName",
    "AbbrevName",
    "Initials",
    "CarScreenName",
    "CarScreenNameShort",
    "CarClassShortName",
    "CarNumber",
    "ClubName",
    "DivisionName",
    "TrackName",
    "TrackDisplayName",
    "TrackDisplayShortName",
    "TrackConfigName",
    "TrackCity",
    "TrackCountry",
    "SeriesName",
    "SessionName",
    "EventType",
    "CarDesignStr",
    "HelmetDesignStr",
    "SuitDesignStr",
    "CarPath",
    "LicString",
    "FlairName",
    "DriverSetupName",
    "DriverSetupLoadTypeName",
    "TrackState",
];

/// Decode iRacing's latin-1, NUL-terminated session string.
pub fn decode(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    bytes[..end].iter().map(|&b| b as char).collect()
}

/// Single-quote free-text values so the YAML parses.
pub fn sanitize_yaml(src: &str) -> String {
    let mut out = String::with_capacity(src.len() + 256);
    for line in src.lines() {
        out.push_str(&sanitize_line(line));
        out.push('\n');
    }
    out
}

fn sanitize_line(line: &str) -> String {
    let indent_len = line.len() - line.trim_start().len();
    let (indent, rest) = line.split_at(indent_len);
    let (dash, body) = match rest.strip_prefix("- ") {
        Some(b) => ("- ", b),
        None => ("", rest),
    };
    let Some(colon) = body.find(": ") else {
        return line.replace('\t', " ");
    };
    let key = &body[..colon];
    if !FREE_TEXT_KEYS.contains(&key) {
        return line.replace('\t', " ");
    }
    let value = body[colon + 2..].trim();
    if value.is_empty() {
        return line.to_string();
    }
    // Already properly double-quoted (e.g. CarNumber: "12").
    if value.len() >= 2
        && value.starts_with('"')
        && value.ends_with('"')
        && !value[1..value.len() - 1].contains('"')
    {
        return line.to_string();
    }
    let escaped = value.replace('\'', "''");
    format!("{indent}{dash}{key}: '{escaped}'")
}

#[derive(Debug, Clone, PartialEq)]
pub struct SessionDef {
    pub num: i32,
    pub kind: SessionKind,
    pub laps: Option<i32>,
    pub time_s: Option<f64>,
    /// The results as they stand, by car.
    pub results: Vec<ResultRow>,
    pub cautions: Option<i32>,
    pub caution_laps: Option<i32>,
    /// Rubber on the track, 0..1: the middle of the game's band.
    pub rubber: Option<f64>,
}

/// One car in the results of a session.
#[derive(Debug, Clone, PartialEq)]
pub struct ResultRow {
    pub car_idx: usize,
    pub laps_led: Option<i32>,
    /// `None` while the car runs.
    pub out_reason: Option<String>,
}

/// One car on the grid: its place overall and in class, from 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridSlot {
    pub car_idx: usize,
    pub position: u32,
    pub class_position: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DriverInfo {
    pub car_idx: usize,
    pub name: String,
    pub team: Option<String>,
    pub number: String,
    pub car_name: Option<String>,
    pub class_name: Option<String>,
    pub class_id: Option<i32>,
    pub irating: Option<i32>,
    pub license: Option<String>,
    pub est_lap_s: Option<f64>,
    pub is_pace_car: bool,
    pub is_spectator: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SessionInfo {
    pub track_name: Option<String>,
    pub track_config: Option<String>,
    pub track_length_m: Option<f64>,
    /// Lap fractions at which the sectors begin.
    pub sectors: Vec<f64>,
    pub sessions: Vec<SessionDef>,
    pub player_car_idx: Option<usize>,
    pub fuel_kg_per_l: Option<f64>,
    pub fuel_capacity_l: Option<f64>,
    pub drivers: Vec<DriverInfo>,
    pub pit_speed_limit_mps: Option<f64>,
    /// Names of the tyre compounds of the player's car, by index.
    pub tyre_compounds: Vec<String>,
    pub incident_limit: Option<i32>,
    /// Where the player's pit box is, as part of the lap.
    pub pit_stall_pct: Option<f64>,
    pub redline_rpm: Option<f64>,
    /// The grid as the qualifying set it.
    pub grid: Vec<GridSlot>,
    pub setup: Option<Setup>,
    /// The whole document, for what is not normalized.
    pub raw: Option<serde_json::Value>,
}

/// `"Chassis/Front/ArbPosition"` → `"P2"`, in the order of the garage.
/// What has no value goes to `empty`.
fn flatten(path: &str, v: &Value, out: &mut Vec<SetupItem>, empty: &mut Vec<String>) {
    match v {
        Value::Mapping(m) => {
            for (k, v) in m {
                let Some(k) = as_string(Some(k)) else {
                    continue;
                };
                let path = if path.is_empty() {
                    k
                } else {
                    format!("{path}/{k}")
                };
                flatten(&path, v, out, empty);
            }
        }
        v => match as_string(Some(v)) {
            Some(value) => out.push(SetupItem {
                path: path.to_string(),
                value,
            }),
            None => empty.push(path.to_string()),
        },
    }
}

fn parse_setup(doc: &Value) -> Option<Setup> {
    let (mut items, mut unavailable) = (Vec::new(), Vec::new());
    flatten("", get(doc, &["CarSetup"])?, &mut items, &mut unavailable);
    items.retain(|i| i.path != "UpdateCount");
    if items.is_empty() {
        return None;
    }
    let flag = |key| as_i64(get(doc, &["DriverInfo", key])).map(|v| v != 0);
    Some(Setup {
        name: as_string(get(doc, &["DriverInfo", "DriverSetupName"])),
        modified: flag("DriverSetupIsModified"),
        passed_tech: flag("DriverSetupPassedTech"),
        items,
        unavailable,
    })
}

/// `"72.00 kph"`, `"45.00 mph"` → m/s.
fn speed_mps(s: &str) -> Option<f64> {
    let mut words = s.split_whitespace();
    let n: f64 = words.next()?.parse().ok()?;
    match words.next()? {
        "mph" => Some(n * 0.44704),
        "kph" | "km/h" => Some(n / 3.6),
        "m/s" => Some(n),
        _ => None,
    }
}

fn get<'a>(v: &'a Value, path: &[&str]) -> Option<&'a Value> {
    path.iter().try_fold(v, |cur, k| cur.get(*k))
}

fn as_string(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::String(s) => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
    .filter(|s| !s.is_empty())
}

fn as_f64(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        // "5.51 km", "3600.0000 sec", "0.75 kg/l"
        Value::String(s) => s.split_whitespace().next()?.parse().ok(),
        _ => None,
    }
}

fn as_i64(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// `SessionTrackRubberState`: the game's band of how much of the line is
/// rubbered in (its own cut-offs, in percent), as the middle of the band.
/// `"carry over"` (from the session before) tells no amount.
fn rubber(state: &str) -> Option<f64> {
    let (from, to) = match state {
        "clean" => (0.0, 4.0),
        "slight usage" => (4.0, 15.0),
        "low usage" => (15.0, 28.0),
        "moderately low usage" => (28.0, 42.0),
        "moderate usage" => (42.0, 57.0),
        "moderately high usage" => (57.0, 71.0),
        "high usage" => (71.0, 84.0),
        "extensive usage" => (84.0, 95.0),
        "maximum usage" => (95.0, 100.0),
        _ => return None,
    };
    Some((from + to) / 200.0)
}

/// Counts the game writes as -1 until it knows them.
fn count(v: Option<&Value>) -> Option<i32> {
    as_i64(v).filter(|n| *n >= 0).map(|n| n as i32)
}

fn session_kind(s: &str) -> SessionKind {
    let s = s.to_ascii_lowercase();
    if s.contains("race") {
        SessionKind::Race
    } else if s.contains("qual") {
        SessionKind::Qualify
    } else if s.contains("warm") {
        SessionKind::Warmup
    } else if s.contains("practice") || s.contains("testing") {
        SessionKind::Practice
    } else {
        SessionKind::Other
    }
}

impl SessionInfo {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let doc: Value = serde_yaml::from_str(&sanitize_yaml(raw)).map_err(|e| e.to_string())?;
        let mut si = SessionInfo {
            track_name: as_string(get(&doc, &["WeekendInfo", "TrackDisplayName"]))
                .or_else(|| as_string(get(&doc, &["WeekendInfo", "TrackName"]))),
            track_config: as_string(get(&doc, &["WeekendInfo", "TrackConfigName"])),
            track_length_m: {
                let raw = as_string(get(&doc, &["WeekendInfo", "TrackLength"]));
                let n = as_f64(get(&doc, &["WeekendInfo", "TrackLength"]));
                n.map(|n| {
                    if raw.as_deref().is_some_and(|r| r.contains("mi")) {
                        n * 1609.344
                    } else {
                        n * 1000.0
                    }
                })
            },
            player_car_idx: as_i64(get(&doc, &["DriverInfo", "DriverCarIdx"])).map(|i| i as usize),
            fuel_kg_per_l: as_f64(get(&doc, &["DriverInfo", "DriverCarFuelKgPerLtr"])),
            fuel_capacity_l: {
                let max = as_f64(get(&doc, &["DriverInfo", "DriverCarFuelMaxLtr"]));
                let pct = as_f64(get(&doc, &["DriverInfo", "DriverCarMaxFuelPct"])).unwrap_or(1.0);
                max.map(|m| m * if pct > 0.0 { pct } else { 1.0 })
            },
            pit_speed_limit_mps: as_string(get(&doc, &["WeekendInfo", "TrackPitSpeedLimit"]))
                .and_then(|s| speed_mps(&s)),
            // A number, or `unlimited`.
            incident_limit: as_i64(get(
                &doc,
                &["WeekendInfo", "WeekendOptions", "IncidentLimit"],
            ))
            .filter(|n| *n > 0)
            .map(|n| n as i32),
            pit_stall_pct: as_f64(get(&doc, &["DriverInfo", "DriverPitTrkPct"]))
                .filter(|p| *p > 0.0 && *p < 1.0),
            redline_rpm: as_f64(get(&doc, &["DriverInfo", "DriverCarRedLine"]))
                .filter(|r| *r > 0.0),
            setup: parse_setup(&doc),
            raw: serde_json::to_value(&doc).ok(),
            ..Default::default()
        };
        if let Some(Value::Sequence(tyres)) = get(&doc, &["DriverInfo", "DriverTires"]) {
            si.tyre_compounds = tyres
                .iter()
                .map(|t| as_string(t.get("TireCompoundType")).unwrap_or_default())
                .collect();
        }

        if let Some(Value::Sequence(sectors)) = get(&doc, &["SplitTimeInfo", "Sectors"]) {
            si.sectors = sectors
                .iter()
                .filter_map(|s| as_f64(s.get("SectorStartPct")))
                .collect();
        }

        if let Some(Value::Sequence(sessions)) = get(&doc, &["SessionInfo", "Sessions"]) {
            for s in sessions {
                let Some(num) = as_i64(s.get("SessionNum")) else {
                    continue;
                };
                let laps = as_string(s.get("SessionLaps")).and_then(|l| l.parse::<i32>().ok());
                let time_s = as_string(s.get("SessionTime"))
                    .filter(|t| !t.contains("unlimited"))
                    .and_then(|t| t.split_whitespace().next()?.parse().ok());
                let results = match s.get("ResultsPositions") {
                    Some(Value::Sequence(rows)) => {
                        rows.iter()
                            .filter_map(|r| {
                                Some(ResultRow {
                                    car_idx: usize::try_from(as_i64(r.get("CarIdx"))?).ok()?,
                                    laps_led: count(r.get("LapsLed")),
                                    // 0 is running.
                                    out_reason: (as_i64(r.get("ReasonOutId")).unwrap_or(0) != 0)
                                        .then(|| {
                                            as_string(r.get("ReasonOutStr"))
                                                .unwrap_or_else(|| "out".into())
                                        }),
                                })
                            })
                            .collect()
                    }
                    _ => Vec::new(),
                };
                si.sessions.push(SessionDef {
                    num: num as i32,
                    kind: session_kind(&as_string(s.get("SessionType")).unwrap_or_default()),
                    laps,
                    time_s,
                    results,
                    cautions: count(s.get("ResultsNumCautionFlags")),
                    caution_laps: count(s.get("ResultsNumCautionLaps")),
                    rubber: as_string(s.get("SessionTrackRubberState")).and_then(|r| rubber(&r)),
                });
            }
        }

        if let Some(Value::Sequence(drivers)) = get(&doc, &["DriverInfo", "Drivers"]) {
            for d in drivers {
                let Some(car_idx) = as_i64(d.get("CarIdx")) else {
                    continue;
                };
                si.drivers.push(DriverInfo {
                    car_idx: car_idx as usize,
                    name: as_string(d.get("UserName")).unwrap_or_else(|| format!("car {car_idx}")),
                    team: as_string(d.get("TeamName")),
                    number: as_string(d.get("CarNumber"))
                        .map(|n| n.trim_matches('"').to_string())
                        .unwrap_or_else(|| car_idx.to_string()),
                    car_name: as_string(d.get("CarScreenNameShort"))
                        .or_else(|| as_string(d.get("CarScreenName"))),
                    class_name: as_string(d.get("CarClassShortName")),
                    class_id: as_i64(d.get("CarClassID")).map(|v| v as i32),
                    irating: as_i64(d.get("IRating")).map(|v| v as i32),
                    license: as_string(d.get("LicString")),
                    est_lap_s: as_f64(d.get("CarClassEstLapTime")),
                    is_pace_car: as_i64(d.get("CarIsPaceCar")).unwrap_or(0) != 0,
                    is_spectator: as_i64(d.get("IsSpectator")).unwrap_or(0) != 0,
                });
            }
        }
        // Both places count from 0 here.
        if let Some(Value::Sequence(rows)) = get(&doc, &["QualifyResultsInfo", "Results"]) {
            si.grid = rows
                .iter()
                .filter_map(|r| {
                    let place = |k| u32::try_from(as_i64(r.get(k))?).ok().map(|p| p + 1);
                    Some(GridSlot {
                        car_idx: usize::try_from(as_i64(r.get("CarIdx"))?).ok()?,
                        position: place("Position")?,
                        class_position: place("ClassPosition")?,
                    })
                })
                .collect();
        }
        Ok(si)
    }

    pub fn session(&self, num: i32) -> Option<&SessionDef> {
        self.sessions.iter().find(|s| s.num == num)
    }
}

#[cfg(test)]
pub(crate) const SAMPLE: &str = r#"---
WeekendInfo:
 TrackName: spa 2024 up
 TrackDisplayName: Circuit de Spa-Francorchamps
 TrackConfigName: Grand Prix Pits
 TrackLength: 6.93 km
SessionInfo:
 Sessions:
 - SessionNum: 0
   SessionLaps: unlimited
   SessionTime: 1800.0000 sec
   SessionType: Practice
 - SessionNum: 2
   SessionLaps: 20
   SessionTime: unlimited
   SessionType: Race
DriverInfo:
 DriverCarIdx: 1
 DriverCarFuelKgPerLtr: 0.750
 DriverCarFuelMaxLtr: 120.000
 DriverCarMaxFuelPct: 0.500
 Drivers:
 - CarIdx: 0
   UserName: Pace Car
   CarNumber: "0"
   CarIsPaceCar: 1
   IsSpectator: 0
 - CarIdx: 1
   UserName: Taro: The "Fast" #1
   TeamName: *Team & Co
   CarNumber: "23"
   CarScreenNameShort: BMW M4 GT3
   CarClassShortName: GT3
   CarClassID: 4083
   CarClassEstLapTime: 137.5000
   IRating: 2345
   CarIsPaceCar: 0
   IsSpectator: 0
 - CarIdx: 2
   UserName: O'Neil
   CarNumber: 7
   CarClassShortName: GT3
   CarClassID: 4083
   IRating: 1800
   CarIsPaceCar: 0
   IsSpectator: 0
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_hostile_names() {
        let s = sanitize_line("   UserName: Taro: The \"Fast\" #1");
        assert_eq!(s, "   UserName: 'Taro: The \"Fast\" #1'");
        assert_eq!(
            sanitize_line(" - UserName: O'Neil"),
            " - UserName: 'O''Neil'"
        );
        assert_eq!(
            sanitize_line("   CarNumber: \"23\""),
            "   CarNumber: \"23\""
        );
        assert_eq!(sanitize_line("   CarIdx: 1"), "   CarIdx: 1");
    }

    const RACE: &str = r#"
WeekendInfo:
 TrackName: ring
 WeekendOptions:
  IncidentLimit: 17
SessionInfo:
 Sessions:
 - SessionNum: 0
   SessionLaps: 10
   SessionTime: unlimited
   SessionType: Race
   SessionTrackRubberState: moderate usage
   ResultsPositions:
   - Position: 1
     ClassPosition: 0
     CarIdx: 3
     LapsLed: 4
     ReasonOutId: 0
     ReasonOutStr: Running
   - Position: 2
     ClassPosition: 1
     CarIdx: 1
     LapsLed: -1
     ReasonOutId: 32
     ReasonOutStr: Disconnected
   ResultsNumCautionFlags: 2
   ResultsNumCautionLaps: -1
 - SessionNum: 1
   SessionType: Practice
   SessionTrackRubberState: carry over
QualifyResultsInfo:
 Results:
 - Position: 0
   ClassPosition: 0
   CarIdx: 1
 - Position: 1
   ClassPosition: 0
   CarIdx: 3
 - Position: -1
   ClassPosition: 0
   CarIdx: 5
DriverInfo:
 DriverPitTrkPct: 0.9312
 DriverCarRedLine: 7800.000
 Drivers:
 - CarIdx: 1
   UserName: Me
   LicString: A 4.99
"#;

    #[test]
    fn parses_limits_results_and_grid() {
        let si = SessionInfo::parse(RACE).unwrap();
        assert_eq!(si.incident_limit, Some(17));
        assert_eq!(si.pit_stall_pct, Some(0.9312));
        assert_eq!(si.redline_rpm, Some(7800.0));
        assert_eq!(si.drivers[0].license.as_deref(), Some("A 4.99"));
        let race = si.session(0).unwrap();
        assert_eq!(
            race.results,
            [
                ResultRow {
                    car_idx: 3,
                    laps_led: Some(4),
                    out_reason: None,
                },
                ResultRow {
                    car_idx: 1,
                    laps_led: None,
                    out_reason: Some("Disconnected".into()),
                },
            ]
        );
        assert_eq!((race.cautions, race.caution_laps), (Some(2), None));
        assert_eq!(race.rubber, Some(0.495));
        let practice = si.session(1).unwrap();
        assert_eq!((practice.rubber, practice.cautions), (None, None));
        assert!(practice.results.is_empty());
        // From 0 in the file, from 1 here; a place below 0 is no place.
        assert_eq!(
            si.grid,
            [
                GridSlot {
                    car_idx: 1,
                    position: 1,
                    class_position: 1,
                },
                GridSlot {
                    car_idx: 3,
                    position: 2,
                    class_position: 1,
                },
            ]
        );
        // Unlimited incidents, no pit box yet, no redline told.
        for (limit, stall, redline) in [("unlimited", "0.0000", "0.000"), ("0", "1.0000", "-1")] {
            let open = RACE
                .replace("IncidentLimit: 17", &format!("IncidentLimit: {limit}"))
                .replace(
                    "DriverPitTrkPct: 0.9312",
                    &format!("DriverPitTrkPct: {stall}"),
                )
                .replace(
                    "DriverCarRedLine: 7800.000",
                    &format!("DriverCarRedLine: {redline}"),
                );
            let si = SessionInfo::parse(&open).unwrap();
            assert_eq!(
                (si.incident_limit, si.pit_stall_pct, si.redline_rpm),
                (None, None, None),
                "{limit} {stall} {redline}"
            );
        }
    }

    #[test]
    fn rubber_is_the_middle_of_the_band() {
        let bands = [
            ("clean", 0.02),
            ("slight usage", 0.095),
            ("low usage", 0.215),
            ("moderately low usage", 0.35),
            ("moderate usage", 0.495),
            ("moderately high usage", 0.64),
            ("high usage", 0.775),
            ("extensive usage", 0.895),
            ("maximum usage", 0.975),
        ];
        for (state, want) in bands {
            let got = rubber(state).unwrap();
            assert!((got - want).abs() < 1e-12, "{state}: {got}");
        }
        assert_eq!(rubber("carry over"), None);
        assert_eq!(count(Some(&Value::from(-1))), None);
        assert_eq!(count(Some(&Value::from(0))), Some(0));
    }

    #[test]
    fn parses_sample() {
        let si = SessionInfo::parse(SAMPLE).unwrap();
        assert_eq!(
            si.track_name.as_deref(),
            Some("Circuit de Spa-Francorchamps")
        );
        assert!((si.track_length_m.unwrap() - 6930.0).abs() < 1e-6);
        assert_eq!(si.player_car_idx, Some(1));
        assert_eq!(si.fuel_capacity_l, Some(60.0));
        assert_eq!(si.sessions.len(), 2);
        let race = si.session(2).unwrap();
        assert_eq!(race.kind, SessionKind::Race);
        assert_eq!(race.laps, Some(20));
        assert_eq!(race.time_s, None);
        assert_eq!(si.session(0).unwrap().time_s, Some(1800.0));
        assert_eq!(si.drivers.len(), 3);
        let me = &si.drivers[1];
        assert_eq!(me.name, "Taro: The \"Fast\" #1");
        assert_eq!(me.team.as_deref(), Some("*Team & Co"));
        assert_eq!(me.number, "23");
        assert_eq!(me.est_lap_s, Some(137.5));
        assert_eq!(si.drivers[2].name, "O'Neil");
        assert_eq!(si.drivers[2].number, "7");
        assert!(si.drivers[0].is_pace_car);
    }

    #[test]
    fn sectors_come_from_the_split_times() {
        assert!(SessionInfo::parse(SAMPLE).unwrap().sectors.is_empty());
        let yaml = format!(
            "{SAMPLE}{}",
            concat!(
                "SplitTimeInfo:\n Sectors:\n - SectorNum: 0\n   SectorStartPct: 0.000000\n",
                " - SectorNum: 1\n   SectorStartPct: 0.332910\n",
            )
        );
        assert_eq!(SessionInfo::parse(&yaml).unwrap().sectors, [0.0, 0.33291]);
    }

    #[test]
    fn reads_the_setup_and_the_rest() {
        let yaml = format!(
            "{SAMPLE}{}",
            concat!(
                "CarSetup:\n UpdateCount: 4\n TiresAero:\n  LeftFront:\n   ColdPressure: 138 kPa\n",
                "   LastTempsOMI: 52C, 52C, 52C\n Chassis:\n  Front:\n   ArbPosition: P2\n",
                "   BumpStiffness: +4 clicks\n   Blades: 3\n  Rear:\n   Empty:\n"
            )
        );
        let yaml = yaml
            .replace(
                " DriverCarIdx: 1\n",
                concat!(
                    " DriverCarIdx: 1\n DriverSetupName: wet: v2 #3.sto\n DriverSetupIsModified: 1\n",
                    " DriverSetupPassedTech: 0\n DriverTires:\n - TireIndex: 0\n   TireCompoundType: \"Hard\"\n"
                ),
            )
            .replace(
                " TrackLength: 6.93 km\n",
                " TrackLength: 6.93 km\n TrackPitSpeedLimit: 72.00 kph\n",
            );
        let si = SessionInfo::parse(&yaml).unwrap();
        let s = si.setup.unwrap();
        assert_eq!(s.name.as_deref(), Some("wet: v2 #3.sto"));
        assert_eq!((s.modified, s.passed_tech), (Some(true), Some(false)));
        let items: Vec<(&str, &str)> = s
            .items
            .iter()
            .map(|i| (i.path.as_str(), i.value.as_str()))
            .collect();
        assert_eq!(
            items,
            [
                ("TiresAero/LeftFront/ColdPressure", "138 kPa"),
                ("TiresAero/LeftFront/LastTempsOMI", "52C, 52C, 52C"),
                ("Chassis/Front/ArbPosition", "P2"),
                ("Chassis/Front/BumpStiffness", "+4 clicks"),
                ("Chassis/Front/Blades", "3"),
            ]
        );
        assert_eq!(s.unavailable, ["Chassis/Rear/Empty"]);
        assert_eq!(si.tyre_compounds, ["Hard"]);
        assert!((si.pit_speed_limit_mps.unwrap() - 20.0).abs() < 1e-9);
        let raw = si.raw.unwrap();
        assert_eq!(raw["WeekendInfo"]["TrackConfigName"], "Grand Prix Pits");
        assert_eq!(raw["DriverInfo"]["Drivers"][1]["IRating"], 2345);
    }

    #[test]
    fn without_a_setup_there_is_none() {
        assert_eq!(SessionInfo::parse(SAMPLE).unwrap().setup, None);
        let only = format!("{SAMPLE}CarSetup:\n UpdateCount: 1\n");
        assert_eq!(SessionInfo::parse(&only).unwrap().setup, None);
    }

    #[test]
    fn speeds_have_units() {
        assert!((speed_mps("72.00 kph").unwrap() - 20.0).abs() < 1e-9);
        assert!((speed_mps("45.00 mph").unwrap() - 20.1168).abs() < 1e-9);
        assert_eq!(speed_mps("20 m/s"), Some(20.0));
        assert_eq!(speed_mps("20 knots"), None);
        assert_eq!(speed_mps("fast kph"), None);
        assert_eq!(speed_mps("20"), None);
    }

    #[test]
    fn sanitize_edge_cases() {
        // Embedded quotes mean it is not a properly quoted scalar.
        assert_eq!(
            sanitize_line(r#"   UserName: "A" and "B""#),
            r#"   UserName: '"A" and "B"'"#
        );
        assert_eq!(sanitize_line(r#"   UserName: "x"#), r#"   UserName: '"x'"#);
        assert_eq!(sanitize_line("   UserName: "), "   UserName: ");
        assert_eq!(
            sanitize_line("\tCarIdx: 1"),
            " CarIdx: 1",
            "tabs are not valid YAML indentation"
        );
        assert_eq!(sanitize_line("no colon here"), "no colon here");
        let doc = sanitize_yaml("A:\n - UserName: x: y\n");
        assert_eq!(doc, "A:\n - UserName: 'x: y'\n");
    }

    #[test]
    fn scalar_helpers() {
        let v: Value =
            serde_yaml::from_str("b: true\ni: '12'\nf: 1.5\nn: 7\ns: ' x '\ne: ''\nl: [1]")
                .unwrap();
        assert_eq!(as_string(v.get("b")).as_deref(), Some("true"));
        assert_eq!(as_string(v.get("n")).as_deref(), Some("7"));
        assert_eq!(as_string(v.get("s")).as_deref(), Some("x"));
        assert_eq!(as_string(v.get("e")), None);
        assert_eq!(as_string(v.get("l")), None);
        assert_eq!(as_i64(v.get("i")), Some(12));
        assert_eq!(as_i64(v.get("f")), Some(1));
        assert_eq!(as_i64(v.get("l")), None);
        assert_eq!(as_f64(v.get("i")), Some(12.0));
        assert_eq!(as_f64(v.get("l")), None);
    }

    #[test]
    fn session_kinds() {
        for (s, k) in [
            ("Race", SessionKind::Race),
            ("Heat Race", SessionKind::Race),
            ("Open Qualify", SessionKind::Qualify),
            ("Lone Qualify", SessionKind::Qualify),
            ("Warmup", SessionKind::Warmup),
            ("Practice", SessionKind::Practice),
            ("Offline Testing", SessionKind::Practice),
            ("Something", SessionKind::Other),
        ] {
            assert_eq!(session_kind(s), k, "{s}");
        }
    }

    #[test]
    fn track_and_fuel_details() {
        let si = SessionInfo::parse(SAMPLE).unwrap();
        assert_eq!(si.track_config.as_deref(), Some("Grand Prix Pits"));
        assert_eq!(si.fuel_kg_per_l, Some(0.75));
        let miles = SAMPLE.replace("TrackLength: 6.93 km", "TrackLength: 2.50 mi");
        let si = SessionInfo::parse(&miles).unwrap();
        assert!((si.track_length_m.unwrap() - 4023.36).abs() < 1e-6);
        // A zero max-fuel percentage means "not restricted".
        let full = SAMPLE.replace("DriverCarMaxFuelPct: 0.500", "DriverCarMaxFuelPct: 0.000");
        assert_eq!(
            SessionInfo::parse(&full).unwrap().fuel_capacity_l,
            Some(120.0)
        );
        let none = SAMPLE.replace(" DriverCarMaxFuelPct: 0.500\n", "");
        assert_eq!(
            SessionInfo::parse(&none).unwrap().fuel_capacity_l,
            Some(120.0)
        );
        let named = SAMPLE.replace(" TrackDisplayName: Circuit de Spa-Francorchamps\n", "");
        assert_eq!(
            SessionInfo::parse(&named).unwrap().track_name.as_deref(),
            Some("spa 2024 up")
        );
        assert!(SessionInfo::parse("a: [").is_err());
    }

    #[test]
    fn decodes_latin1_until_nul() {
        assert_eq!(decode(b"Jos\xe9\0garbage"), "José");
    }
}
