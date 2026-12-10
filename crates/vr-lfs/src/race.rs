//! What InSim tells about the race: every player, their laps, splits, pit
//! stops, penalties and flags, and the session around them.
//!
//! InSim sends events (a lap done, a split passed, a pit stop) rather than a
//! table, so [`Race`] keeps the table up to date. Gaps come from the timing
//! lines: each car's race time at each split and at the finish line, against
//! the leader's at the same line of the same lap.

use std::collections::{BTreeMap, VecDeque};

use serde_json::{Value, json};

use crate::layout::{self, View, cci, isp, tiny};
use crate::text;

/// `PENALTY_x`.
pub mod penalty {
    pub const DT: u8 = 1;
    pub const DT_VALID: u8 = 2;
    pub const SG: u8 = 3;
    pub const SG_VALID: u8 = 4;
    pub const S30: u8 = 5;
    pub const S45: u8 = 6;
}

/// `IS_NPL.SetF` bits.
pub const SETF_TC_ENABLE: u8 = 2;
pub const SETF_ABS_ENABLE: u8 = 4;
/// `IS_NPL.PType` bits.
const PTYPE_AI: u8 = 2;
const PTYPE_REMOTE: u8 = 4;
/// `HOSTF_MUST_PIT` in `IS_RST.Flags`.
const HOSTF_MUST_PIT: u16 = 64;
/// `IS_STA.Flags`: in game.
const ISS_GAME: u16 = 1;
/// `CONF_PENALTY_DT | CONF_PENALTY_SG | CONF_DID_NOT_PIT`.
const CONF_DISQ: u8 = 4 | 8 | 64;
/// `IS_RST.Timing & 0xc0`: standard lap timing.
const TIMING_STANDARD: u8 = 0x40;
/// Timing lines kept per car: 100 laps of a finish line and three splits.
const CROSSINGS: usize = 400;
/// Events kept for the extras.
const LOG: usize = 32;
/// `Fuel`, `Fuel200`, `FuelAdd` when `/showfuel` is off.
const NO_FUEL: u8 = 255;

/// One player in the race (a driver in a car, AI included).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Player {
    pub plid: u8,
    pub ucid: u8,
    pub ptype: u8,
    pub flags: u16,
    pub name: String,
    pub plate: Option<String>,
    pub car: Option<String>,
    /// RL, RR, FL, FR.
    pub tyres: [u8; 4],
    pub setf: u8,
    pub fuel_pct: Option<u8>,

    pub node: Option<u16>,
    /// The lap being driven (`CompCar.Lap`).
    pub lap: Option<u16>,
    pub position: Option<u8>,
    pub info: u8,
    pub speed_mps: Option<f64>,

    pub laps_done: Option<u16>,
    pub last_lap_ms: Option<u32>,
    pub best_lap_ms: Option<u32>,
    pub best_lap_num: Option<u16>,
    /// This lap's split times, by split number - 1.
    pub split_ms: Vec<Option<u32>>,
    pub sector_s: Vec<Option<f64>>,
    pub best_sector_s: Vec<Option<f64>>,
    /// Race time (ms) at each timing line: 4 × laps done + split number.
    pub crossings: BTreeMap<u32, u32>,
    pub num_stops: u8,
    pub penalty: u8,
    pub fuel200: Option<u8>,

    /// The pit lane fact while in the pit lane (`PITLANE_x`, not exit).
    pub pit_lane: Option<u8>,
    /// Between `IS_PIT` and `IS_PSF`.
    pub in_stall: bool,
    pub last_stop_ms: Option<u32>,
    /// In the pit garage (`IS_PLP`) until it drives out again.
    pub in_garage: bool,
    pub blue: bool,
    pub yellow: bool,
    pub finished: bool,
    pub confirm: Option<u8>,
    pub grid: Option<u32>,
}

impl Player {
    /// Laps completed: as the last lap told, else from the lap being driven.
    pub fn completed(&self) -> Option<u16> {
        let from_lap = self.lap.filter(|l| *l > 0).map(|l| l - 1);
        match (self.laps_done, from_lap) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        }
    }

    pub fn is_ai(&self) -> bool {
        self.ptype & PTYPE_AI != 0
    }

    pub fn is_remote(&self) -> bool {
        self.ptype & PTYPE_REMOTE != 0
    }

    pub fn disqualified(&self) -> bool {
        self.confirm.is_some_and(|c| c & CONF_DISQ != 0)
    }

    fn cross(&mut self, at: u32, etime: u32) {
        self.crossings.insert(at, etime);
        while self.crossings.len() > CROSSINGS {
            self.crossings.pop_first();
        }
    }

    fn sector(&mut self, i: usize, s: Option<f64>) {
        if self.sector_s.len() <= i {
            self.sector_s.resize(i + 1, None);
            self.best_sector_s.resize(i + 1, None);
        }
        self.sector_s[i] = s;
        if let Some(s) = s
            && self.best_sector_s[i].is_none_or(|b| s < b)
        {
            self.best_sector_s[i] = Some(s);
        }
    }

    /// Sectors ending at splits missed before split `k` (1-based) or the
    /// line: not known this lap.
    fn missed(&mut self, k: usize) {
        for j in (0..k).rev() {
            if self.split_ms.get(j).copied().flatten().is_some() {
                break;
            }
            self.sector(j, None);
        }
    }

    /// Forgets the timing of a session that has ended.
    fn restart(&mut self) {
        *self = Self {
            plid: self.plid,
            ucid: self.ucid,
            ptype: self.ptype,
            flags: self.flags,
            name: std::mem::take(&mut self.name),
            plate: self.plate.take(),
            car: self.car.take(),
            tyres: self.tyres,
            setf: self.setf,
            fuel_pct: self.fuel_pct,
            in_garage: self.in_garage,
            ..Self::default()
        };
    }
}

fn some_time(ms: Option<u32>) -> Option<u32> {
    ms.filter(|t| *t > 0)
}

fn fuel(v: Option<u8>) -> Option<u8> {
    v.filter(|f| *f != NO_FUEL)
}

/// What one InSim packet changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Nothing that makes a frame.
    Other,
    /// Every car's position is new: the last `IS_MCI` of a set, an `IS_NLP`.
    Cars,
}

#[derive(Debug, Default)]
pub struct Race {
    pub players: BTreeMap<u8, Player>,
    /// UCID → (user name, nickname).
    conns: BTreeMap<u8, (Option<String>, String)>,
    sta: Option<Vec<u8>>,
    rst: Option<Vec<u8>>,
    version: Option<Value>,
    pub session_num: i32,
    /// The race time from `SMALL_RTP` (ms) and the wall clock it came at.
    rtp: Option<(u32, i64)>,
    /// `TINY_REN`: back to the race setup screen.
    race_over: bool,
    results: BTreeMap<u8, Value>,
    log: VecDeque<Value>,
}

impl Race {
    /// Takes one InSim packet. Anything not a packet read here is ignored.
    pub fn ingest(&mut self, p: &[u8], now_ms: i64) -> Change {
        let Some(layout) = p.get(1).and_then(|t| layout::insim_layout(*t)) else {
            return Change::Other;
        };
        let v = View::new(layout, p);
        let b = |n: &str| v.i64(n).and_then(|x| u8::try_from(x).ok());
        let reqi = b("ReqI").unwrap_or(0);
        let plid = b("PLID");
        match p[1] {
            isp::VER => self.version = Some(Value::Object(v.object())),
            isp::TINY => match b("SubT") {
                Some(tiny::REN) => self.race_over = true,
                Some(tiny::CLR) => self.players.clear(),
                _ => {}
            },
            isp::SMALL => {
                if b("SubT") == Some(layout::SMALL_RTP)
                    && let Some(t) = v.u32("UVal")
                {
                    self.rtp = Some((t, now_ms));
                }
            }
            isp::STA => self.sta = Some(p.to_vec()),
            isp::RST => {
                // Sent at each start; a reply to our request is not one.
                if reqi == 0 {
                    if self.rst.is_some() {
                        self.session_num += 1;
                    }
                    for pl in self.players.values_mut() {
                        pl.restart();
                    }
                    self.race_over = false;
                    self.results.clear();
                    self.log.clear();
                    self.rtp = Some((0, now_ms));
                }
                self.rst = Some(p.to_vec());
            }
            isp::NCN => {
                if let Some(ucid) = b("UCID") {
                    let pname = v.text("PName").map(|n| text::plain(&n));
                    self.conns
                        .insert(ucid, (v.text("UName"), pname.unwrap_or_default()));
                }
            }
            isp::CNL => {
                if let Some(ucid) = b("UCID") {
                    self.conns.remove(&ucid);
                }
            }
            isp::CPR => {
                if let Some(ucid) = b("UCID") {
                    let name = text::plain(&v.text("PName").unwrap_or_default());
                    let plate = v.text("Plate");
                    if let Some(c) = self.conns.get_mut(&ucid) {
                        c.1.clone_from(&name);
                    }
                    for pl in self.players.values_mut().filter(|pl| pl.ucid == ucid) {
                        pl.name.clone_from(&name);
                        pl.plate.clone_from(&plate);
                    }
                }
            }
            isp::NPL => {
                // NumP 0: a join request, not a player yet.
                if let Some(plid) = plid
                    && b("NumP") != Some(0)
                {
                    self.player(plid, &v);
                }
            }
            isp::PLP => {
                if let Some(pl) = plid.and_then(|id| self.players.get_mut(&id)) {
                    pl.in_garage = true;
                    pl.pit_lane = None;
                    pl.in_stall = false;
                }
            }
            isp::PLL => {
                if let Some(id) = plid {
                    self.players.remove(&id);
                }
            }
            isp::LAP => self.lap(&v),
            isp::SPX => self.split(&v),
            isp::PIT => {
                if let Some(pl) = plid.and_then(|id| self.players.get_mut(&id)) {
                    pl.in_stall = true;
                    pl.pit_lane.get_or_insert(1);
                    pl.num_stops = b("NumStops").unwrap_or(pl.num_stops);
                    pl.penalty = b("Penalty").unwrap_or(pl.penalty);
                    for (i, t) in v.arr::<4>("Tyres").into_iter().enumerate() {
                        if let Some(t) = t.filter(|t| *t < 255.0) {
                            pl.tyres[i] = t as u8;
                        }
                    }
                }
                self.note(&v, "pit");
            }
            isp::PSF => {
                if let Some(pl) = plid.and_then(|id| self.players.get_mut(&id)) {
                    pl.in_stall = false;
                    pl.last_stop_ms = v.u32("STime");
                }
                self.note(&v, "pit stop finished");
            }
            isp::PLA => {
                if let Some(pl) = plid.and_then(|id| self.players.get_mut(&id)) {
                    let fact = b("Fact").unwrap_or(0);
                    pl.pit_lane = (fact != 0).then_some(fact);
                    if fact == 0 {
                        pl.in_stall = false;
                    }
                }
            }
            isp::PEN => {
                if let Some(pl) = plid.and_then(|id| self.players.get_mut(&id)) {
                    pl.penalty = b("NewPen").unwrap_or(0);
                }
                self.note(&v, "penalty");
            }
            isp::TOC => {
                if let (Some(pl), Some(new)) =
                    (plid.and_then(|id| self.players.get_mut(&id)), b("NewUCID"))
                {
                    pl.ucid = new;
                    if let Some((_, name)) = self.conns.get(&new) {
                        pl.name.clone_from(name);
                    }
                }
                self.note(&v, "take over");
            }
            isp::FLG => {
                if let Some(pl) = plid.and_then(|id| self.players.get_mut(&id)) {
                    let on = b("OffOn") == Some(1);
                    match b("Flag") {
                        Some(1) => pl.blue = on,
                        Some(2) => pl.yellow = on,
                        _ => {}
                    }
                }
            }
            isp::FIN => {
                if let Some(pl) = plid.and_then(|id| self.players.get_mut(&id)) {
                    pl.finished = true;
                    pl.confirm = b("Confirm");
                }
                self.note(&v, "finished");
            }
            isp::RES => {
                if let Some(pl) = plid.and_then(|id| self.players.get_mut(&id)) {
                    pl.finished = true;
                    pl.confirm = b("Confirm");
                    if let Some(bt) = some_time(v.u32("BTime"))
                        && pl.best_lap_ms.is_none_or(|b| bt < b)
                    {
                        pl.best_lap_ms = Some(bt);
                    }
                }
                if let Some(n) = b("ResultNum").filter(|n| *n != 255) {
                    let mut o = v.object();
                    for k in ["UName", "PName"] {
                        if let Some(Value::String(s)) = o.get_mut(k) {
                            *s = text::plain(s);
                        }
                    }
                    self.results.insert(n, Value::Object(o));
                }
            }
            isp::REO => {
                let n = usize::from(b("NumP").unwrap_or(0)).min(layout::MAX_PLAYERS);
                for i in 0..n {
                    let Some(id) = b(&format!("PLID[{i}]")) else {
                        continue;
                    };
                    if let Some(pl) = self.players.get_mut(&id) {
                        pl.grid = Some(i as u32 + 1);
                    }
                }
            }
            isp::NLP => {
                let n = usize::from(b("NumP").unwrap_or(0)).min(layout::MAX_PLAYERS);
                for i in 0..n {
                    let Some(c) = v.sub(&format!("Info[{i}]")) else {
                        break;
                    };
                    self.place(&c, None);
                }
                return Change::Cars;
            }
            isp::MCI => {
                let n = usize::from(b("NumC").unwrap_or(0)).min(layout::MCI_MAX_CARS);
                let mut last = false;
                for i in 0..n {
                    let Some(c) = v.sub(&format!("Info[{i}]")) else {
                        break;
                    };
                    let info = c.i64("Info").unwrap_or(0) as u8;
                    last |= info & cci::LAST != 0;
                    self.place(&c, Some(info));
                }
                if last {
                    return Change::Cars;
                }
            }
            isp::CRS => self.note(&v, "car reset"),
            _ => {}
        }
        Change::Other
    }

    fn player(&mut self, plid: u8, v: &View<'_>) {
        let b = |n: &str| v.i64(n).and_then(|x| u8::try_from(x).ok());
        let pl = self.players.entry(plid).or_insert_with(|| Player {
            plid,
            ..Player::default()
        });
        pl.ucid = b("UCID").unwrap_or(0);
        pl.ptype = b("PType").unwrap_or(0);
        pl.flags = v.i64("Flags").unwrap_or(0) as u16;
        pl.name = text::plain(&v.text("PName").unwrap_or_default());
        pl.plate = v.text("Plate");
        pl.car = v.text("CName");
        let t = v.arr::<4>("Tyres");
        pl.tyres = t.map(|x| x.unwrap_or(255.0) as u8);
        pl.setf = b("SetF").unwrap_or(0);
        pl.fuel_pct = fuel(b("Fuel"));
        // Leaving the pits: back on track.
        pl.in_garage = false;
        pl.pit_lane = None;
        pl.in_stall = false;
    }

    /// A `CompCar` or a `NodeLap`.
    fn place(&mut self, c: &View<'_>, info: Option<u8>) {
        let Some(pl) = c
            .i64("PLID")
            .and_then(|id| self.players.get_mut(&(id as u8)))
        else {
            return;
        };
        pl.node = c.i64("Node").map(|n| n as u16);
        pl.lap = c.i64("Lap").map(|n| n as u16);
        pl.position = c.i64("Position").map(|n| n as u8).filter(|p| *p > 0);
        if let Some(info) = info {
            pl.info = info;
            pl.speed_mps = c.f64("Speed").map(|s| s * 100.0 / 32768.0);
        }
    }

    fn lap(&mut self, v: &View<'_>) {
        let splits = self.splits();
        let Some(pl) = v
            .i64("PLID")
            .and_then(|id| self.players.get_mut(&(id as u8)))
        else {
            return;
        };
        let Some(done) = v.i64("LapsDone").map(|n| n as u16) else {
            return;
        };
        let lt = some_time(v.u32("LTime"));
        pl.laps_done = Some(done);
        pl.last_lap_ms = lt;
        if let Some(lt) = lt
            && pl.best_lap_ms.is_none_or(|b| lt < b)
        {
            pl.best_lap_ms = Some(lt);
            pl.best_lap_num = Some(done);
        }
        pl.num_stops = v.i64("NumStops").map_or(pl.num_stops, |n| n as u8);
        pl.penalty = v.i64("Penalty").map_or(pl.penalty, |n| n as u8);
        pl.fuel200 = fuel(v.i64("Fuel200").map(|n| n as u8));
        // The last sector: from the last split to the line.
        let n = splits.unwrap_or(pl.split_ms.len());
        let from = if n == 0 {
            Some(0)
        } else {
            pl.split_ms.get(n - 1).copied().flatten()
        };
        let last = lt
            .zip(from)
            .map(|(l, s)| f64::from(l.saturating_sub(s)) / 1000.0);
        pl.sector(n, last);
        pl.missed(n);
        pl.split_ms.clear();
        if let Some(e) = v.u32("ETime") {
            pl.cross(4 * u32::from(done), e);
        }
    }

    fn split(&mut self, v: &View<'_>) {
        let Some(pl) = v
            .i64("PLID")
            .and_then(|id| self.players.get_mut(&(id as u8)))
        else {
            return;
        };
        let Some(k) = v
            .i64("Split")
            .map(|n| n as usize)
            .filter(|k| (1..=3).contains(k))
        else {
            return;
        };
        let st = some_time(v.u32("STime"));
        if pl.split_ms.len() < k {
            pl.split_ms.resize(k, None);
        }
        pl.split_ms[k - 1] = st;
        let before = if k == 1 { Some(0) } else { pl.split_ms[k - 2] };
        let sector = st
            .zip(before)
            .map(|(s, b)| f64::from(s.saturating_sub(b)) / 1000.0);
        pl.sector(k - 1, sector);
        pl.missed(k - 1);
        pl.penalty = v.i64("Penalty").map_or(pl.penalty, |n| n as u8);
        pl.num_stops = v.i64("NumStops").map_or(pl.num_stops, |n| n as u8);
        pl.fuel200 = fuel(v.i64("Fuel200").map(|n| n as u8));
        if let Some(e) = v.u32("ETime") {
            let done = u32::from(pl.completed().unwrap_or(0));
            pl.cross(4 * done + k as u32, e);
        }
    }

    fn note(&mut self, v: &View<'_>, what: &str) {
        if self.log.len() == LOG {
            self.log.pop_front();
        }
        let mut o = v.object();
        for k in ["Size", "Type", "ReqI"] {
            o.remove(k);
        }
        self.log.push_back(json!({"event": what, "packet": o}));
    }

    fn view<'a>(&self, bytes: &'a Option<Vec<u8>>, l: &'a layout::Layout) -> Option<View<'a>> {
        bytes.as_deref().map(|b| View::new(l, b))
    }

    fn sta(&self) -> Option<View<'_>> {
        self.view(&self.sta, &layout::STA)
    }

    fn rst(&self) -> Option<View<'_>> {
        self.view(&self.rst, &layout::RST)
    }

    /// Whether InSim has told anything about the session yet.
    pub fn known(&self) -> bool {
        self.sta.is_some() || self.rst.is_some()
    }

    /// Split lines in use under standard lap timing.
    pub fn splits(&self) -> Option<usize> {
        let t = self.rst()?.i64("Timing")? as u8;
        (t & 0xc0 == TIMING_STANDARD).then_some(usize::from(t & 0x03))
    }

    /// `RaceLaps` and `QualMins`, from the race start or else the state.
    fn laps_mins(&self) -> Option<(u8, u8)> {
        let v = self.rst().or_else(|| self.sta())?;
        Some((v.i64("RaceLaps")? as u8, v.i64("QualMins")? as u8))
    }

    pub fn kind(&self) -> vr_core::SessionKind {
        use vr_core::SessionKind;
        if self.sta().and_then(|s| s.i64("RaceInProg")) == Some(2) {
            return SessionKind::Qualify;
        }
        match self.laps_mins() {
            Some((0, 0)) => SessionKind::Practice,
            Some((0, _)) => SessionKind::Qualify,
            Some((255, _)) | None => SessionKind::Other,
            Some(_) => SessionKind::Race,
        }
    }

    /// Laps of a race of so many laps.
    pub fn laps_total(&self) -> Option<i32> {
        match self.laps_mins()?.0 {
            rl @ 1..=99 => Some(i32::from(rl)),
            rl @ 100..=190 => Some((i32::from(rl) - 100) * 10 + 100),
            _ => None,
        }
    }

    /// Length of qualifying while it runs, else of a race of so many hours.
    pub fn time_total_s(&self) -> Option<f64> {
        let (rl, qm) = self.laps_mins()?;
        if self.kind() == vr_core::SessionKind::Qualify {
            return (qm > 0).then(|| f64::from(qm) * 60.0);
        }
        match rl {
            191..=238 => Some(f64::from(rl - 190) * 3600.0),
            _ => None,
        }
    }

    pub fn must_pit(&self) -> bool {
        self.rst()
            .and_then(|r| r.i64("Flags"))
            .is_some_and(|f| f as u16 & HOSTF_MUST_PIT != 0)
    }

    /// Race time, as last told and counted on since by the wall clock.
    pub fn time_s(&self, now_ms: i64) -> Option<f64> {
        let (t, at) = self.rtp?;
        Some((f64::from(t) + (now_ms - at).max(0) as f64) / 1000.0)
    }

    pub fn in_game(&self) -> Option<bool> {
        let s = self.sta()?;
        Some(s.i64("Flags")? as u16 & ISS_GAME != 0 && s.i64("RaceInProg")? != 0)
    }

    pub fn race_over(&self) -> bool {
        self.race_over
    }

    pub fn track_code(&self) -> Option<String> {
        self.rst()
            .and_then(|r| r.text("Track"))
            .or_else(|| self.sta()?.text("Track"))
    }

    pub fn view_plid(&self) -> Option<u8> {
        self.sta()?
            .i64("ViewPLID")
            .map(|p| p as u8)
            .filter(|p| *p != 0)
    }

    /// The one human driving on this computer, if there is exactly one.
    pub fn local_plid(&self) -> Option<u8> {
        let mut local = self
            .players
            .values()
            .filter(|p| !p.is_ai() && !p.is_remote());
        let first = local.next()?;
        local.next().is_none().then_some(first.plid)
    }

    /// Where `node` lies around the lap, from the finish line.
    pub fn lap_pct(&self, node: u16) -> Option<f64> {
        let r = self.rst()?;
        let n = r.i64("NumNodes").filter(|n| *n > 0)?;
        let finish = r.i64("Finish")?;
        let node = i64::from(node);
        (node < n).then(|| (node - finish).rem_euclid(n) as f64 / n as f64)
    }

    /// Where the sectors begin, as lap fractions, under standard timing.
    pub fn sectors(&self) -> Vec<f64> {
        let (Some(r), Some(n)) = (self.rst(), self.splits()) else {
            return Vec::new();
        };
        let mut out = vec![0.0];
        for k in 1..=n {
            match r
                .i64(&format!("Split{k}"))
                .and_then(|s| self.lap_pct(s as u16))
            {
                Some(p) if p > *out.last().unwrap_or(&0.0) => out.push(p),
                _ => return Vec::new(),
            }
        }
        if out.len() == 1 { Vec::new() } else { out }
    }

    /// The car in first place.
    pub fn leader(&self) -> Option<&Player> {
        self.players.values().find(|p| p.position == Some(1))
    }

    /// Time behind the leader at the last timing line `pl` crossed.
    pub fn gap_s(&self, pl: &Player) -> Option<f64> {
        let leader = self.leader()?;
        if leader.plid == pl.plid {
            return Some(0.0);
        }
        let (at, t) = pl.crossings.last_key_value()?;
        let lt = leader.crossings.get(at)?;
        (t >= lt).then(|| f64::from(t - lt) / 1000.0)
    }

    /// Weather and wind as LFS tells them: a number for the lighting and
    /// the strength of the wind.
    pub fn weather_wind(&self) -> Option<(u8, u8)> {
        let v = self.rst().or_else(|| self.sta())?;
        Some((v.i64("Weather")? as u8, v.i64("Wind")? as u8))
    }

    /// Everything kept, for the extras.
    pub fn info(&self) -> Value {
        let mut o = serde_json::Map::new();
        if let Some(v) = &self.version {
            o.insert("version".into(), v.clone());
        }
        if let Some(s) = self.sta() {
            o.insert("state".into(), Value::Object(s.object()));
        }
        if let Some(r) = self.rst() {
            o.insert("race_start".into(), Value::Object(r.object()));
        }
        let conns: Vec<Value> = self
            .conns
            .iter()
            .map(|(id, (u, p))| json!({"UCID": id, "UName": u, "PName": p}))
            .collect();
        o.insert("connections".into(), conns.into());
        let players: Vec<Value> = self
            .players
            .values()
            .map(|p| {
                json!({
                    "PLID": p.plid,
                    "UCID": p.ucid,
                    "PName": p.name,
                    "Plate": p.plate,
                    "CName": p.car,
                    "ai": p.is_ai(),
                    "remote": p.is_remote(),
                    "Tyres": p.tyres,
                    "Fuel": p.fuel_pct,
                    "Fuel200": p.fuel200,
                    "Penalty": p.penalty,
                    "NumStops": p.num_stops,
                    "lastStopMs": p.last_stop_ms,
                    "pitLane": p.pit_lane,
                    "inGarage": p.in_garage,
                    "finished": p.finished,
                    "Confirm": p.confirm,
                })
            })
            .collect();
        o.insert("players".into(), players.into());
        o.insert(
            "results".into(),
            self.results.values().cloned().collect::<Vec<_>>().into(),
        );
        o.insert(
            "events".into(),
            self.log.iter().cloned().collect::<Vec<_>>().into(),
        );
        Value::Object(o)
    }
}
