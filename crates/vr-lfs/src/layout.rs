//! The byte layouts of what Live for Speed sends, as declared in the game's
//! `doc/InSim.txt` (InSim version 10, <https://www.lfs.net/programmer/insim>)
//! and `doc/OutSimPack.txt`.
//!
//! Field names are the C names of those files. Every struct is naturally
//! aligned, so `#pragma pack(4)` places them as the game does. Little-endian
//! throughout.

use std::sync::LazyLock;

pub use vr_core::layout::{Layout, Ty, View, Writer};
use vr_core::layout::{def, pad};

/// The InSim version this adapter is written for (`IS_ISI.InSimVer`).
pub const INSIM_VERSION: u8 = 10;

/// `ISP_*`: the second byte of every InSim packet.
pub mod isp {
    pub const ISI: u8 = 1;
    pub const VER: u8 = 2;
    pub const TINY: u8 = 3;
    pub const SMALL: u8 = 4;
    pub const STA: u8 = 5;
    pub const RST: u8 = 17;
    pub const NCN: u8 = 18;
    pub const CNL: u8 = 19;
    pub const CPR: u8 = 20;
    pub const NPL: u8 = 21;
    pub const PLP: u8 = 22;
    pub const PLL: u8 = 23;
    pub const LAP: u8 = 24;
    pub const SPX: u8 = 25;
    pub const PIT: u8 = 26;
    pub const PSF: u8 = 27;
    pub const PLA: u8 = 28;
    pub const PEN: u8 = 30;
    pub const TOC: u8 = 31;
    pub const FLG: u8 = 32;
    pub const FIN: u8 = 34;
    pub const RES: u8 = 35;
    pub const REO: u8 = 36;
    pub const NLP: u8 = 37;
    pub const MCI: u8 = 38;
    pub const CRS: u8 = 41;
}

/// `TINY_*`: the fourth byte of an `IS_TINY`.
pub mod tiny {
    pub const NONE: u8 = 0;
    pub const SST: u8 = 7;
    pub const GTM: u8 = 8;
    pub const REN: u8 = 11;
    pub const CLR: u8 = 12;
    pub const NCN: u8 = 13;
    pub const NPL: u8 = 14;
    pub const RES: u8 = 15;
    pub const REO: u8 = 18;
    pub const RST: u8 = 19;
}

/// `SMALL_RTP`: race time, the reply to `TINY_GTM`.
pub const SMALL_RTP: u8 = 6;

/// `ISF_MCI`: receive `IS_MCI` packets.
pub const ISF_MCI: u16 = 32;

/// Fields every InSim packet begins with. `Size` is the length / 4.
fn head(fourth: &'static str) -> [vr_core::layout::Def; 4] {
    [
        def("Size", Ty::U8),
        def("Type", Ty::U8),
        def("ReqI", Ty::U8),
        def(fourth, Ty::U8),
    ]
}

fn insim(name: &'static str, fourth: &'static str, rest: &[vr_core::layout::Def]) -> Layout {
    let mut defs = head(fourth).to_vec();
    defs.extend_from_slice(rest);
    Layout::new(name, 4, &defs)
}

/// The four-byte header alone; also `IS_TINY`, `IS_PLP`, `IS_PLL`, `IS_CRS`.
pub static HEADER: LazyLock<Layout> = LazyLock::new(|| insim("IS_TINY", "SubT", &[]));

/// `IS_PLP`, `IS_PLL` and `IS_CRS`: the header with the player's id.
pub static PLAYER: LazyLock<Layout> = LazyLock::new(|| insim("IS_PLP", "PLID", &[]));

pub static ISI: LazyLock<Layout> = LazyLock::new(|| {
    insim(
        "IS_ISI",
        "Zero",
        &[
            def("UDPPort", Ty::U16),
            def("Flags", Ty::U16),
            def("InSimVer", Ty::U8),
            def("Prefix", Ty::U8),
            def("Interval", Ty::U16).unit("ms"),
            def("Admin", Ty::Str(16)),
            def("IName", Ty::Str(16)),
        ],
    )
});

pub static SMALL: LazyLock<Layout> =
    LazyLock::new(|| insim("IS_SMALL", "SubT", &[def("UVal", Ty::U32)]));

pub static VER: LazyLock<Layout> = LazyLock::new(|| {
    insim(
        "IS_VER",
        "Zero",
        &[
            def("Version", Ty::Str(8)),
            def("Product", Ty::Str(6)),
            def("InSimVer", Ty::U8),
            pad("Spare", 1),
        ],
    )
});

pub static STA: LazyLock<Layout> = LazyLock::new(|| {
    insim(
        "IS_STA",
        "Zero",
        &[
            def("ReplaySpeed", Ty::F32),
            def("Flags", Ty::U16).desc("ISS state flags"),
            def("InGameCam", Ty::U8),
            def("ViewPLID", Ty::U8),
            def("NumP", Ty::U8),
            def("NumConns", Ty::U8),
            def("NumFinished", Ty::U8),
            def("RaceInProg", Ty::U8).desc("0 no race, 1 race, 2 qualifying"),
            def("QualMins", Ty::U8).unit("min"),
            def("RaceLaps", Ty::U8),
            pad("Sp2", 1),
            def("ServerStatus", Ty::U8),
            def("Track", Ty::Str(6)),
            def("Weather", Ty::U8),
            def("Wind", Ty::U8).desc("0 off, 1 weak, 2 strong"),
        ],
    )
});

pub static RST: LazyLock<Layout> = LazyLock::new(|| {
    insim(
        "IS_RST",
        "Zero",
        &[
            def("RaceLaps", Ty::U8),
            def("QualMins", Ty::U8).unit("min"),
            def("NumP", Ty::U8),
            def("Timing", Ty::U8),
            def("Track", Ty::Str(6)),
            def("Weather", Ty::U8),
            def("Wind", Ty::U8),
            def("Flags", Ty::U16).desc("HOSTF race flags"),
            def("NumNodes", Ty::U16),
            def("Finish", Ty::U16),
            def("Split1", Ty::U16),
            def("Split2", Ty::U16),
            def("Split3", Ty::U16),
        ],
    )
});

pub static NCN: LazyLock<Layout> = LazyLock::new(|| {
    insim(
        "IS_NCN",
        "UCID",
        &[
            def("UName", Ty::Str(24)),
            def("PName", Ty::Str(24)),
            def("Admin", Ty::U8),
            def("Total", Ty::U8),
            def("Flags", Ty::U8),
            pad("Sp3", 1),
        ],
    )
});

pub static CNL: LazyLock<Layout> = LazyLock::new(|| {
    insim(
        "IS_CNL",
        "UCID",
        &[def("Reason", Ty::U8), def("Total", Ty::U8), pad("Sp2", 2)],
    )
});

pub static CPR: LazyLock<Layout> = LazyLock::new(|| {
    insim(
        "IS_CPR",
        "UCID",
        &[def("PName", Ty::Str(24)), def("Plate", Ty::Str(8))],
    )
});

pub static NPL: LazyLock<Layout> = LazyLock::new(|| {
    insim(
        "IS_NPL",
        "PLID",
        &[
            def("UCID", Ty::U8),
            def("PType", Ty::U8).desc("bit 0 female, bit 1 AI, bit 2 remote"),
            def("Flags", Ty::U16),
            def("PName", Ty::Str(24)),
            def("Plate", Ty::Str(8)),
            def("CName", Ty::Str(4)),
            def("SName", Ty::Str(16)),
            def("Tyres", Ty::U8).n(4).desc("RL, RR, FL, FR"),
            def("H_Mass", Ty::U8).unit("kg"),
            def("H_TRes", Ty::U8).unit("%"),
            def("Model", Ty::U8),
            def("Pass", Ty::U8),
            def("RWAdj", Ty::U8),
            def("FWAdj", Ty::U8),
            def("RIFlags", Ty::U8),
            pad("Sp3", 1),
            def("SetF", Ty::U8),
            def("NumP", Ty::U8),
            def("Config", Ty::U8),
            def("Fuel", Ty::U8).unit("%"),
        ],
    )
});

pub static LAP: LazyLock<Layout> = LazyLock::new(|| {
    insim(
        "IS_LAP",
        "PLID",
        &[
            def("LTime", Ty::U32).unit("ms"),
            def("ETime", Ty::U32).unit("ms"),
            def("LapsDone", Ty::U16),
            def("Flags", Ty::U16),
            pad("Sp0", 1),
            def("Penalty", Ty::U8),
            def("NumStops", Ty::U8),
            def("Fuel200", Ty::U8),
        ],
    )
});

pub static SPX: LazyLock<Layout> = LazyLock::new(|| {
    insim(
        "IS_SPX",
        "PLID",
        &[
            def("STime", Ty::U32).unit("ms"),
            def("ETime", Ty::U32).unit("ms"),
            def("Split", Ty::U8),
            def("Penalty", Ty::U8),
            def("NumStops", Ty::U8),
            def("Fuel200", Ty::U8),
        ],
    )
});

pub static PIT: LazyLock<Layout> = LazyLock::new(|| {
    insim(
        "IS_PIT",
        "PLID",
        &[
            def("LapsDone", Ty::U16),
            def("Flags", Ty::U16),
            def("FuelAdd", Ty::U8).unit("%"),
            def("Penalty", Ty::U8),
            def("NumStops", Ty::U8),
            pad("Sp3", 1),
            def("Tyres", Ty::U8)
                .n(4)
                .desc("RL, RR, FL, FR; 255 not changed"),
            def("Work", Ty::U32).desc("PSE pit work flags"),
            pad("Spare", 4),
        ],
    )
});

pub static PSF: LazyLock<Layout> = LazyLock::new(|| {
    insim(
        "IS_PSF",
        "PLID",
        &[def("STime", Ty::U32).unit("ms"), pad("Spare", 4)],
    )
});

/// `IS_PLA`, `IS_PEN`, `IS_TOC`, `IS_FLG`: four bytes after the header.
fn four(name: &'static str, a: &'static str, b: &'static str, c: &'static str) -> Layout {
    insim(
        name,
        "PLID",
        &[
            def(a, Ty::U8),
            def(b, Ty::U8),
            def(c, Ty::U8),
            pad("Sp3", 1),
        ],
    )
}

pub static PLA: LazyLock<Layout> = LazyLock::new(|| four("IS_PLA", "Fact", "Sp1", "Sp2"));
pub static PEN: LazyLock<Layout> = LazyLock::new(|| four("IS_PEN", "OldPen", "NewPen", "Reason"));
pub static TOC: LazyLock<Layout> = LazyLock::new(|| four("IS_TOC", "OldUCID", "NewUCID", "Sp2"));
pub static FLG: LazyLock<Layout> = LazyLock::new(|| four("IS_FLG", "OffOn", "Flag", "CarBehind"));

pub static FIN: LazyLock<Layout> = LazyLock::new(|| {
    insim(
        "IS_FIN",
        "PLID",
        &[
            def("TTime", Ty::U32).unit("ms"),
            def("BTime", Ty::U32).unit("ms"),
            pad("SpA", 1),
            def("NumStops", Ty::U8),
            def("Confirm", Ty::U8),
            pad("SpB", 1),
            def("LapsDone", Ty::U16),
            def("Flags", Ty::U16),
        ],
    )
});

pub static RES: LazyLock<Layout> = LazyLock::new(|| {
    insim(
        "IS_RES",
        "PLID",
        &[
            def("UName", Ty::Str(24)),
            def("PName", Ty::Str(24)),
            def("Plate", Ty::Str(8)),
            def("CName", Ty::Str(4)),
            def("TTime", Ty::U32).unit("ms"),
            def("BTime", Ty::U32).unit("ms"),
            pad("SpA", 1),
            def("NumStops", Ty::U8),
            def("Confirm", Ty::U8),
            pad("SpB", 1),
            def("LapsDone", Ty::U16),
            def("Flags", Ty::U16),
            def("ResultNum", Ty::U8),
            def("NumRes", Ty::U8),
            def("PSeconds", Ty::U16).unit("s"),
        ],
    )
});

/// Players in race at most (`REO_MAX_PLAYERS`, `NLP_MAX_CARS`).
pub const MAX_PLAYERS: usize = 48;
/// `CompCar`s in one `IS_MCI` at most.
pub const MCI_MAX_CARS: usize = 16;

pub static REO: LazyLock<Layout> =
    LazyLock::new(|| insim("IS_REO", "NumP", &[def("PLID", Ty::U8).n(MAX_PLAYERS)]));

pub static NODE_LAP: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(
        "NodeLap",
        4,
        &[
            def("Node", Ty::U16),
            def("Lap", Ty::U16),
            def("PLID", Ty::U8),
            def("Position", Ty::U8),
        ],
    )
});

pub static NLP: LazyLock<Layout> = LazyLock::new(|| {
    insim(
        "IS_NLP",
        "NumP",
        &[def("Info", Ty::Struct(&NODE_LAP)).n(MAX_PLAYERS)],
    )
});

pub static COMP_CAR: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(
        "CompCar",
        4,
        &[
            def("Node", Ty::U16),
            def("Lap", Ty::U16),
            def("PLID", Ty::U8),
            def("Position", Ty::U8),
            def("Info", Ty::U8),
            pad("Sp3", 1),
            def("X", Ty::I32).unit("m/65536"),
            def("Y", Ty::I32).unit("m/65536"),
            def("Z", Ty::I32).unit("m/65536"),
            def("Speed", Ty::U16).desc("32768 = 100 m/s"),
            def("Direction", Ty::U16),
            def("Heading", Ty::U16),
            def("AngVel", Ty::I16),
        ],
    )
});

pub static MCI: LazyLock<Layout> = LazyLock::new(|| {
    insim(
        "IS_MCI",
        "NumC",
        &[def("Info", Ty::Struct(&COMP_CAR)).n(MCI_MAX_CARS)],
    )
});

/// `CompCar.Info` bits.
pub mod cci {
    pub const BLUE: u8 = 1;
    pub const YELLOW: u8 = 2;
    pub const OOB: u8 = 4;
    pub const RETIRED: u8 = 8;
    pub const LAST: u8 = 128;
}

/// The InSim layout of packet type `ty`, for the ones read here.
pub fn insim_layout(ty: u8) -> Option<&'static Layout> {
    Some(match ty {
        isp::VER => &VER,
        isp::TINY => &HEADER,
        isp::PLP | isp::PLL | isp::CRS => &PLAYER,
        isp::SMALL => &SMALL,
        isp::STA => &STA,
        isp::RST => &RST,
        isp::NCN => &NCN,
        isp::CNL => &CNL,
        isp::CPR => &CPR,
        isp::NPL => &NPL,
        isp::LAP => &LAP,
        isp::SPX => &SPX,
        isp::PIT => &PIT,
        isp::PSF => &PSF,
        isp::PLA => &PLA,
        isp::PEN => &PEN,
        isp::TOC => &TOC,
        isp::FLG => &FLG,
        isp::FIN => &FIN,
        isp::RES => &RES,
        isp::REO => &REO,
        isp::NLP => &NLP,
        isp::MCI => &MCI,
        _ => return None,
    })
}

/// `OutGaugePack`. The trailing `ID` is sent only when `OutGauge ID` is set.
pub static OUTGAUGE: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(
        "OutGaugePack",
        4,
        &[
            def("Time", Ty::U32).unit("ms"),
            def("Car", Ty::Str(4)),
            def("Flags", Ty::U16).desc("OG_x"),
            def("Gear", Ty::U8).desc("0 reverse, 1 neutral, 2 first..."),
            def("PLID", Ty::U8),
            def("Speed", Ty::F32).unit("m/s"),
            def("RPM", Ty::F32).unit("rpm"),
            def("Turbo", Ty::F32).unit("bar"),
            def("EngTemp", Ty::F32).unit("C"),
            def("Fuel", Ty::F32).desc("0 to 1"),
            def("OilPressure", Ty::F32).unit("bar"),
            def("OilTemp", Ty::F32).unit("C"),
            def("DashLights", Ty::U32).desc("DL_x available"),
            def("ShowLights", Ty::U32).desc("DL_x switched on"),
            def("Throttle", Ty::F32).desc("0 to 1"),
            def("Brake", Ty::F32).desc("0 to 1"),
            def("Clutch", Ty::F32).desc("0 to 1, pedal"),
            def("Display1", Ty::Str(16)),
            def("Display2", Ty::Str(16)),
            def("ID", Ty::I32),
        ],
    )
});

/// `OutGaugePack` without and with its `ID`.
pub const OUTGAUGE_SIZES: [usize; 2] = [92, 96];

/// `DL_x`: bits of `DashLights` / `ShowLights`, with their channel names.
pub const DASH_LIGHTS: [(u32, &str); 18] = [
    (0, "shift"),
    (1, "full_beam"),
    (2, "handbrake"),
    (3, "pit_speed"),
    (4, "tc"),
    (5, "signal_left"),
    (6, "signal_right"),
    (7, "signal_any"),
    (8, "oil_warn"),
    (9, "battery"),
    (10, "abs"),
    (11, "engine"),
    (12, "fog_rear"),
    (13, "fog_front"),
    (14, "dipped"),
    (15, "fuel_warn"),
    (16, "sidelights"),
    (17, "neutral"),
];

/// `OutSimMain`, also the body of the plain `OutSimPack`.
pub static OS_MAIN: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(
        "OutSimMain",
        4,
        &[
            def("AngVel", Ty::F32).n(3).unit("rad/s"),
            def("Heading", Ty::F32)
                .unit("rad")
                .desc("anticlockwise from above"),
            def("Pitch", Ty::F32).unit("rad"),
            def("Roll", Ty::F32).unit("rad"),
            def("Accel", Ty::F32).n(3).unit("m/s^2"),
            def("Vel", Ty::F32).n(3).unit("m/s"),
            def("Pos", Ty::I32).n(3).unit("m/65536"),
        ],
    )
});

pub static OS_INPUTS: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(
        "OutSimInputs",
        4,
        &[
            def("Throttle", Ty::F32),
            def("Brake", Ty::F32),
            def("InputSteer", Ty::F32).unit("rad"),
            def("Clutch", Ty::F32),
            def("Handbrake", Ty::F32),
        ],
    )
});

pub static OS_WHEEL: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(
        "OutSimWheel",
        4,
        &[
            def("SuspDeflect", Ty::F32)
                .unit("m")
                .desc("compression from unloaded"),
            def("Steer", Ty::F32).unit("rad"),
            def("XForce", Ty::F32).unit("N"),
            def("YForce", Ty::F32).unit("N"),
            def("VerticalLoad", Ty::F32).unit("N"),
            def("AngVel", Ty::F32).unit("rad/s"),
            def("LeanRelToRoad", Ty::F32).unit("rad"),
            def("AirTemp", Ty::U8).unit("C"),
            def("SlipFraction", Ty::U8).desc("0 to 255"),
            def("Touching", Ty::U8),
            pad("Sp3", 1),
            def("SlipRatio", Ty::F32),
            def("TanSlipAngle", Ty::F32),
        ],
    )
});

/// The plain `OutSimPack` (`OutSim Opts 0`); `ID` only with `OutSim ID`.
pub static OUTSIM: LazyLock<Layout> = LazyLock::new(|| {
    Layout::new(
        "OutSimPack",
        4,
        &[
            def("Time", Ty::U32).unit("ms"),
            def("Main", Ty::Struct(&OS_MAIN)),
            def("ID", Ty::I32),
        ],
    )
});

/// The plain `OutSimPack` without and with its `ID`.
pub const OUTSIM_SIZES: [usize; 2] = [64, 68];

/// `OSO_x`: what `OutSim Opts` adds to the packet.
pub mod oso {
    pub const HEADER: u16 = 0x01;
    pub const ID: u16 = 0x02;
    pub const TIME: u16 = 0x04;
    pub const MAIN: u16 = 0x08;
    pub const INPUTS: u16 = 0x10;
    pub const DRIVE: u16 = 0x20;
    pub const DISTANCE: u16 = 0x40;
    pub const WHEELS: u16 = 0x80;
    pub const EXTRA_1: u16 = 0x100;
}

/// `OutSimPack2` as `OutSim Opts opts` lays it out.
pub fn outsim2(opts: u16) -> Layout {
    let mut d = Vec::new();
    let on = |bit: u16| opts & bit != 0;
    if on(oso::HEADER) {
        d.push(def("Header", Ty::Str(4)));
    }
    if on(oso::ID) {
        d.push(def("ID", Ty::I32));
    }
    if on(oso::TIME) {
        d.push(def("Time", Ty::U32).unit("ms"));
    }
    if on(oso::MAIN) {
        d.push(def("Main", Ty::Struct(&OS_MAIN)));
    }
    if on(oso::INPUTS) {
        d.push(def("Inputs", Ty::Struct(&OS_INPUTS)));
    }
    if on(oso::DRIVE) {
        d.extend([
            def("Gear", Ty::U8).desc("0 reverse, 1 neutral, 2 first..."),
            pad("Sp1", 3),
            def("EngineAngVel", Ty::F32).unit("rad/s"),
            def("MaxTorqueAtVel", Ty::F32).unit("Nm"),
        ]);
    }
    if on(oso::DISTANCE) {
        d.extend([
            def("CurrentLapDist", Ty::F32).unit("m"),
            def("IndexedDistance", Ty::F32).unit("m"),
        ]);
    }
    if on(oso::WHEELS) {
        d.push(
            def("Wheels", Ty::Struct(&OS_WHEEL))
                .n(4)
                .desc("RL, RR, FL, FR"),
        );
    }
    if on(oso::EXTRA_1) {
        d.extend([def("SteerTorque", Ty::F32).unit("Nm"), pad("Spare", 4)]);
    }
    Layout::new("OutSimPack2", 4, &d)
}

/// The `OutSim Opts` values read: all data (`1ff`, as the 0.6V notes put
/// it), and the same without `ID` or without the extra block. Each starts
/// with the `LFST` header and has its own size.
pub const OUTSIM_OPTS: [u16; 4] = [0x1ff, 0x1fd, 0xff, 0xfd];

pub static OUTSIM2: LazyLock<Vec<(u16, Layout)>> =
    LazyLock::new(|| OUTSIM_OPTS.iter().map(|o| (*o, outsim2(*o))).collect());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_the_documented_ones() {
        let size = |l: &Layout| l.size;
        assert_eq!(size(&ISI), 44);
        assert_eq!(size(&VER), 20);
        assert_eq!(size(&STA), 28);
        assert_eq!(size(&RST), 28);
        assert_eq!(size(&NCN), 56);
        assert_eq!(size(&CNL), 8);
        assert_eq!(size(&CPR), 36);
        assert_eq!(size(&NPL), 76);
        assert_eq!(size(&LAP), 20);
        assert_eq!(size(&SPX), 16);
        assert_eq!(size(&PIT), 24);
        assert_eq!(size(&PSF), 12);
        assert_eq!(size(&PLA), 8);
        assert_eq!(size(&PEN), 8);
        assert_eq!(size(&FLG), 8);
        assert_eq!(size(&TOC), 8);
        assert_eq!(size(&FIN), 20);
        assert_eq!(size(&RES), 84);
        assert_eq!(size(&REO), 52);
        assert_eq!(size(&SMALL), 8);
        assert_eq!(size(&HEADER), 4);
        assert_eq!(size(&NODE_LAP), 6);
        assert_eq!(size(&COMP_CAR), 28);
        assert_eq!(size(&MCI), 4 + 16 * 28);
        assert_eq!(size(&NLP), 4 + 48 * 6);
        assert_eq!(size(&OUTGAUGE), OUTGAUGE_SIZES[1]);
        assert_eq!(size(&OUTSIM), OUTSIM_SIZES[1]);
        assert_eq!(size(&OS_MAIN), 60);
        assert_eq!(size(&OS_INPUTS), 20);
        assert_eq!(size(&OS_WHEEL), 40);
        let sizes: Vec<usize> = OUTSIM2.iter().map(|(_, l)| l.size).collect();
        // 4 + 4 + 4 + 60 + 20 + 12 + 8 + 4 * 40 + 8.
        assert_eq!(sizes, [280, 276, 272, 268]);
        assert_eq!(outsim2(0).size, 0);
    }

    #[test]
    fn fields_sit_where_the_c_structs_put_them() {
        let at = |l: &Layout, n: &str| l.locate(n, u32::MAX).unwrap().1;
        assert_eq!(at(&OUTGAUGE, "Speed"), 12);
        assert_eq!(at(&OUTGAUGE, "DashLights"), 40);
        assert_eq!(at(&OUTGAUGE, "Display1"), 60);
        assert_eq!(at(&OUTGAUGE, "ID"), 92);
        assert_eq!(at(&COMP_CAR, "X"), 8);
        assert_eq!(at(&COMP_CAR, "AngVel"), 26);
        assert_eq!(at(&MCI, "Info[1].PLID"), 4 + 28 + 4);
        assert_eq!(at(&NLP, "Info[2].Position"), 4 + 12 + 5);
        assert_eq!(at(&NPL, "Tyres[2]"), 62);
        assert_eq!(at(&NPL, "Fuel"), 75);
        assert_eq!(at(&RES, "PSeconds"), 82);
        assert_eq!(at(&RST, "Split3"), 26);
        assert_eq!(at(&STA, "Track"), 20);
        let all = &OUTSIM2[0].1;
        assert_eq!(at(all, "Main.Heading"), 12 + 12);
        assert_eq!(at(all, "Gear"), 12 + 60 + 20);
        assert_eq!(at(all, "CurrentLapDist"), 12 + 60 + 20 + 12);
        assert_eq!(at(all, "Wheels[1].VerticalLoad"), 112 + 40 + 16);
        assert_eq!(at(all, "Wheels[0].AirTemp"), 112 + 28);
        assert_eq!(at(all, "SteerTorque"), 272);
        assert_eq!(at(&OUTSIM, "Main.Pos[2]"), 4 + 56);
    }

    #[test]
    fn every_read_packet_has_a_layout() {
        for ty in [
            isp::VER,
            isp::TINY,
            isp::SMALL,
            isp::STA,
            isp::RST,
            isp::NCN,
            isp::CNL,
            isp::CPR,
            isp::NPL,
            isp::PLP,
            isp::PLL,
            isp::LAP,
            isp::SPX,
            isp::PIT,
            isp::PSF,
            isp::PLA,
            isp::PEN,
            isp::TOC,
            isp::FLG,
            isp::FIN,
            isp::RES,
            isp::REO,
            isp::NLP,
            isp::MCI,
            isp::CRS,
        ] {
            let l = insim_layout(ty).unwrap();
            assert!(l.size >= 4 && l.size.is_multiple_of(4), "{}", l.name);
        }
        assert_eq!(insim_layout(isp::RES).unwrap().name, "IS_RES");
        assert_eq!(insim_layout(isp::FLG).unwrap().name, "IS_FLG");
        assert_eq!(insim_layout(isp::PLL).unwrap().name, "IS_PLP");
        assert_eq!(insim_layout(isp::TINY).unwrap().name, "IS_TINY");
        assert!(insim_layout(isp::ISI).is_none(), "sent, not read");
        assert!(insim_layout(0).is_none());
    }
}
