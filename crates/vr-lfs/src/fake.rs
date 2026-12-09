//! Packets as Live for Speed would send them, for tests and fake games.

use crate::layout::{
    self, COMP_CAR, FIN, FLG, HEADER, LAP, Layout, MCI, NCN, NLP, NODE_LAP, NPL, OUTGAUGE, OUTSIM,
    OUTSIM2, PEN, PIT, PLA, PSF, REO, RES, RST, SMALL, SPX, STA, VER, Writer, cci, isp,
};

/// An InSim packet of type `ty`: numbers and texts by field name, `Size`
/// and `Type` filled in.
pub fn insim(ty: u8, l: &'static Layout, nums: &[(&str, f64)], texts: &[(&str, &str)]) -> Vec<u8> {
    let mut w = Writer::new(l);
    for (n, v) in nums {
        w.set(n, *v);
    }
    for (n, s) in texts {
        w.text(n, s);
    }
    w.set("Size", (l.size / 4) as f64)
        .set("Type", f64::from(ty));
    w.bytes
}

/// `IS_TINY` (or `IS_PLP`, `IS_PLL`, `IS_CRS`: the fourth byte is the PLID).
pub fn tiny(ty: u8, reqi: u8, fourth: u8) -> Vec<u8> {
    insim(
        ty,
        &HEADER,
        &[("ReqI", f64::from(reqi)), ("SubT", f64::from(fourth))],
        &[],
    )
}

pub fn rtp(ms: u32) -> Vec<u8> {
    insim(
        isp::SMALL,
        &SMALL,
        &[
            ("ReqI", 1.0),
            ("SubT", f64::from(layout::SMALL_RTP)),
            ("UVal", f64::from(ms)),
        ],
        &[],
    )
}

pub fn ver() -> Vec<u8> {
    insim(
        isp::VER,
        &VER,
        &[("ReqI", 1.0), ("InSimVer", 10.0)],
        &[("Version", "0.8C"), ("Product", "S3")],
    )
}

/// `IS_STA` in game: race (1) or qualifying (2), the viewed player.
pub fn sta(race_in_prog: u8, laps: u8, qual_mins: u8, track: &str, view: u8) -> Vec<u8> {
    insim(
        isp::STA,
        &STA,
        &[
            ("ReplaySpeed", 1.0),
            ("Flags", 1.0),
            ("ViewPLID", f64::from(view)),
            ("RaceInProg", f64::from(race_in_prog)),
            ("RaceLaps", f64::from(laps)),
            ("QualMins", f64::from(qual_mins)),
            ("Weather", 1.0),
            ("Wind", 2.0),
        ],
        &[("Track", track)],
    )
}

/// The track's path for `IS_RST`.
#[derive(Debug, Clone, Copy)]
pub struct Path {
    pub nodes: u16,
    pub finish: u16,
    pub splits: [u16; 3],
    /// `Timing`: 0x40 standard timing plus the number of splits.
    pub timing: u8,
}

impl Default for Path {
    fn default() -> Self {
        Self {
            nodes: 400,
            finish: 10,
            splits: [110, 210, 310],
            timing: 0x43,
        }
    }
}

pub fn rst(reqi: u8, laps: u8, qual_mins: u8, track: &str, path: Path, flags: u16) -> Vec<u8> {
    insim(
        isp::RST,
        &RST,
        &[
            ("ReqI", f64::from(reqi)),
            ("RaceLaps", f64::from(laps)),
            ("QualMins", f64::from(qual_mins)),
            ("Timing", f64::from(path.timing)),
            ("Weather", 1.0),
            ("Wind", 2.0),
            ("Flags", f64::from(flags)),
            ("NumNodes", f64::from(path.nodes)),
            ("Finish", f64::from(path.finish)),
            ("Split1", f64::from(path.splits[0])),
            ("Split2", f64::from(path.splits[1])),
            ("Split3", f64::from(path.splits[2])),
        ],
        &[("Track", track)],
    )
}

pub fn ncn(ucid: u8, uname: &str, pname: &str) -> Vec<u8> {
    insim(
        isp::NCN,
        &NCN,
        &[("UCID", f64::from(ucid))],
        &[("UName", uname), ("PName", pname)],
    )
}

/// A player in a car. `ptype`: bit 1 AI, bit 2 remote. `setf`: bit 1 TC,
/// bit 2 ABS.
#[derive(Debug, Clone)]
pub struct Npl {
    pub plid: u8,
    pub ucid: u8,
    pub ptype: u8,
    pub name: String,
    pub plate: String,
    pub car: String,
    pub tyres: [u8; 4],
    pub setf: u8,
    pub flags: u16,
    /// Percent; 255 when the host hides it.
    pub fuel: u8,
}

impl Npl {
    pub fn new(plid: u8, name: &str, plate: &str) -> Self {
        Self {
            plid,
            ucid: plid,
            ptype: 4,
            name: name.into(),
            plate: plate.into(),
            car: "FXR".into(),
            tyres: [1; 4],
            setf: 0,
            flags: 0,
            fuel: 255,
        }
    }

    pub fn bytes(&self) -> Vec<u8> {
        let mut nums = vec![
            ("PLID", f64::from(self.plid)),
            ("UCID", f64::from(self.ucid)),
            ("PType", f64::from(self.ptype)),
            ("SetF", f64::from(self.setf)),
            ("NumP", 2.0),
            ("Fuel", f64::from(self.fuel)),
            ("Flags", f64::from(self.flags)),
        ];
        let names: Vec<String> = (0..4).map(|i| format!("Tyres[{i}]")).collect();
        for (i, n) in names.iter().enumerate() {
            nums.push((n, f64::from(self.tyres[i])));
        }
        insim(
            isp::NPL,
            &NPL,
            &nums,
            &[
                ("PName", &self.name),
                ("Plate", &self.plate),
                ("CName", &self.car),
            ],
        )
    }
}

pub fn lap(plid: u8, ltime: u32, etime: u32, done: u16, stops: u8, penalty: u8) -> Vec<u8> {
    insim(
        isp::LAP,
        &LAP,
        &[
            ("PLID", f64::from(plid)),
            ("LTime", f64::from(ltime)),
            ("ETime", f64::from(etime)),
            ("LapsDone", f64::from(done)),
            ("Penalty", f64::from(penalty)),
            ("NumStops", f64::from(stops)),
            ("Fuel200", 255.0),
        ],
        &[],
    )
}

pub fn spx(plid: u8, split: u8, stime: u32, etime: u32) -> Vec<u8> {
    insim(
        isp::SPX,
        &SPX,
        &[
            ("PLID", f64::from(plid)),
            ("STime", f64::from(stime)),
            ("ETime", f64::from(etime)),
            ("Split", f64::from(split)),
            ("Fuel200", 255.0),
        ],
        &[],
    )
}

pub fn pit(plid: u8, done: u16, stops: u8, tyres: [u8; 4]) -> Vec<u8> {
    insim(
        isp::PIT,
        &PIT,
        &[
            ("PLID", f64::from(plid)),
            ("LapsDone", f64::from(done)),
            ("FuelAdd", 255.0),
            ("NumStops", f64::from(stops)),
            ("Tyres[0]", f64::from(tyres[0])),
            ("Tyres[1]", f64::from(tyres[1])),
            ("Tyres[2]", f64::from(tyres[2])),
            ("Tyres[3]", f64::from(tyres[3])),
        ],
        &[],
    )
}

pub fn psf(plid: u8, stime: u32) -> Vec<u8> {
    insim(
        isp::PSF,
        &PSF,
        &[("PLID", f64::from(plid)), ("STime", f64::from(stime))],
        &[],
    )
}

/// `Fact`: 0 exit, 1 enter, 2 no purpose, 3 drive-through, 4 stop-go.
pub fn pla(plid: u8, fact: u8) -> Vec<u8> {
    insim(
        isp::PLA,
        &PLA,
        &[("PLID", f64::from(plid)), ("Fact", f64::from(fact))],
        &[],
    )
}

pub fn pen(plid: u8, old: u8, new: u8, reason: u8) -> Vec<u8> {
    insim(
        isp::PEN,
        &PEN,
        &[
            ("PLID", f64::from(plid)),
            ("OldPen", f64::from(old)),
            ("NewPen", f64::from(new)),
            ("Reason", f64::from(reason)),
        ],
        &[],
    )
}

/// `flag`: 1 given blue, 2 causing yellow.
pub fn flg(plid: u8, on: bool, flag: u8) -> Vec<u8> {
    insim(
        isp::FLG,
        &FLG,
        &[
            ("PLID", f64::from(plid)),
            ("OffOn", f64::from(u8::from(on))),
            ("Flag", f64::from(flag)),
        ],
        &[],
    )
}

pub fn fin(plid: u8, ttime: u32, btime: u32, done: u16, confirm: u8) -> Vec<u8> {
    insim(
        isp::FIN,
        &FIN,
        &[
            ("PLID", f64::from(plid)),
            ("TTime", f64::from(ttime)),
            ("BTime", f64::from(btime)),
            ("LapsDone", f64::from(done)),
            ("Confirm", f64::from(confirm)),
        ],
        &[],
    )
}

pub fn res(plid: u8, name: &str, result: u8, btime: u32, confirm: u8) -> Vec<u8> {
    insim(
        isp::RES,
        &RES,
        &[
            ("PLID", f64::from(plid)),
            ("BTime", f64::from(btime)),
            ("Confirm", f64::from(confirm)),
            ("ResultNum", f64::from(result)),
            ("NumRes", 2.0),
        ],
        &[("UName", "user"), ("PName", name), ("CName", "FXR")],
    )
}

pub fn reo(order: &[u8]) -> Vec<u8> {
    let names: Vec<String> = (0..order.len()).map(|i| format!("PLID[{i}]")).collect();
    let mut nums = vec![("NumP", order.len() as f64)];
    for (i, n) in names.iter().enumerate() {
        nums.push((n, f64::from(order[i])));
    }
    insim(isp::REO, &REO, &nums, &[])
}

/// One car of an `IS_MCI` / `IS_NLP`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Car {
    pub plid: u8,
    pub node: u16,
    /// The lap being driven.
    pub lap: u16,
    pub position: u8,
    /// `CCI_x` bits; `CCI_LAST` is added to the last car.
    pub info: u8,
    pub speed_mps: f64,
}

/// One `IS_MCI` holding every car (up to 16).
pub fn mci(cars: &[Car]) -> Vec<u8> {
    let mut w = Writer::new(&MCI);
    for (i, c) in cars.iter().enumerate() {
        let mut cc = Writer::new(&COMP_CAR);
        let last = if i + 1 == cars.len() { cci::LAST } else { 0 };
        cc.set("Node", f64::from(c.node))
            .set("Lap", f64::from(c.lap))
            .set("PLID", f64::from(c.plid))
            .set("Position", f64::from(c.position))
            .set("Info", f64::from(c.info | last))
            .set("Speed", c.speed_mps * 32768.0 / 100.0);
        w.bytes(&format!("Info[{i}]"), &cc.bytes);
    }
    let len = 4 + cars.len() * COMP_CAR.size;
    w.set("Size", (len / 4) as f64)
        .set("Type", f64::from(isp::MCI))
        .set("NumC", cars.len() as f64);
    w.bytes.truncate(len);
    w.bytes
}

pub fn nlp(cars: &[Car]) -> Vec<u8> {
    let mut w = Writer::new(&NLP);
    for (i, c) in cars.iter().enumerate() {
        let mut nl = Writer::new(&NODE_LAP);
        nl.set("Node", f64::from(c.node))
            .set("Lap", f64::from(c.lap))
            .set("PLID", f64::from(c.plid))
            .set("Position", f64::from(c.position));
        w.bytes(&format!("Info[{i}]"), &nl.bytes);
    }
    let len = (4 + cars.len() * NODE_LAP.size).div_ceil(4) * 4;
    w.set("Size", (len / 4) as f64)
        .set("Type", f64::from(isp::NLP))
        .set("NumP", cars.len() as f64);
    w.bytes.truncate(len);
    w.bytes
}

/// An OutGauge packet.
#[derive(Debug, Clone)]
pub struct Gauge {
    pub time_ms: u32,
    pub car: String,
    pub plid: u8,
    /// 0 reverse, 1 neutral, 2 first...
    pub gear: u8,
    pub speed_mps: f64,
    pub rpm: f64,
    pub turbo: f64,
    pub eng_temp: f64,
    pub fuel: f64,
    pub oil_pressure: f64,
    pub oil_temp: f64,
    pub dash: u32,
    pub show: u32,
    pub throttle: f64,
    pub brake: f64,
    /// The pedal.
    pub clutch: f64,
    pub display1: String,
    pub id: Option<i32>,
}

impl Default for Gauge {
    fn default() -> Self {
        Self {
            time_ms: 1000,
            car: "FXR".into(),
            plid: 1,
            gear: 4,
            speed_mps: 50.0,
            rpm: 6500.0,
            turbo: 0.8,
            eng_temp: 90.0,
            fuel: 0.5,
            oil_pressure: 0.0,
            oil_temp: 0.0,
            dash: 0,
            show: 0,
            throttle: 1.0,
            brake: 0.0,
            clutch: 0.0,
            display1: "Fuel 50%".into(),
            id: None,
        }
    }
}

impl Gauge {
    pub fn bytes(&self) -> Vec<u8> {
        let mut w = Writer::new(&OUTGAUGE);
        w.set("Time", f64::from(self.time_ms))
            .text("Car", &self.car)
            .set("Gear", f64::from(self.gear))
            .set("PLID", f64::from(self.plid))
            .set("Speed", self.speed_mps)
            .set("RPM", self.rpm)
            .set("Turbo", self.turbo)
            .set("EngTemp", self.eng_temp)
            .set("Fuel", self.fuel)
            .set("OilPressure", self.oil_pressure)
            .set("OilTemp", self.oil_temp)
            .set("DashLights", f64::from(self.dash))
            .set("ShowLights", f64::from(self.show))
            .set("Throttle", self.throttle)
            .set("Brake", self.brake)
            .set("Clutch", self.clutch)
            .text("Display1", &self.display1);
        // `Car` fills its four bytes: no NUL.
        let car = self.car.as_bytes();
        w.bytes[4..4 + car.len().min(4)].copy_from_slice(&car[..car.len().min(4)]);
        match self.id {
            Some(id) => {
                w.set("ID", f64::from(id));
                w.bytes
            }
            None => w.bytes[..92].to_vec(),
        }
    }
}

/// An OutSim packet: the plain one or, with `opts`, `OutSimPack2`.
#[derive(Debug, Clone)]
pub struct Motion {
    pub opts: u16,
    pub time_ms: u32,
    pub heading: f64,
    pub ang_vel: [f64; 3],
    pub accel: [f64; 3],
    pub vel: [f64; 3],
    pub throttle: f64,
    pub brake: f64,
    pub clutch: f64,
    pub gear: u8,
    pub engine_rad_s: f64,
    /// RL, RR, FL, FR.
    pub loads: [f64; 4],
    pub deflect: [f64; 4],
    pub id: Option<i32>,
}

impl Default for Motion {
    fn default() -> Self {
        Self {
            opts: 0,
            time_ms: 1000,
            heading: 0.0,
            ang_vel: [0.0; 3],
            accel: [0.0; 3],
            vel: [0.0, 40.0, 0.0],
            throttle: 0.5,
            brake: 0.25,
            clutch: 0.0,
            gear: 3,
            engine_rad_s: 600.0,
            loads: [3000.0, 3100.0, 3200.0, 3300.0],
            deflect: [0.01, 0.02, 0.03, 0.04],
            id: None,
        }
    }
}

impl Motion {
    pub fn bytes(&self) -> Vec<u8> {
        let main = |w: &mut Writer<'_>| {
            w.set("Main.Heading", self.heading)
                .set_all("Main.AngVel", &self.ang_vel)
                .set_all("Main.Accel", &self.accel)
                .set_all("Main.Vel", &self.vel);
        };
        if self.opts == 0 {
            let mut w = Writer::new(&OUTSIM);
            w.set("Time", f64::from(self.time_ms));
            main(&mut w);
            return match self.id {
                Some(id) => {
                    w.set("ID", f64::from(id));
                    w.bytes
                }
                None => w.bytes[..64].to_vec(),
            };
        }
        let l = &OUTSIM2
            .iter()
            .find(|(o, _)| *o == self.opts)
            .expect("an OutSim Opts value read")
            .1;
        let mut w = Writer::new(l);
        w.text("Header", "LFS");
        w.bytes[3] = b'T';
        w.set("Time", f64::from(self.time_ms));
        if l.field("ID").is_some() {
            w.set("ID", f64::from(self.id.unwrap_or(7)));
        }
        main(&mut w);
        w.set("Inputs.Throttle", self.throttle)
            .set("Inputs.Brake", self.brake)
            .set("Inputs.Clutch", self.clutch)
            .set("Gear", f64::from(self.gear))
            .set("EngineAngVel", self.engine_rad_s)
            .set("CurrentLapDist", 123.0)
            .set("IndexedDistance", 456.0);
        for i in 0..4 {
            w.set(&format!("Wheels[{i}].VerticalLoad"), self.loads[i])
                .set(&format!("Wheels[{i}].SuspDeflect"), self.deflect[i])
                .set(&format!("Wheels[{i}].AirTemp"), 60.0);
        }
        w.bytes
    }
}
