//! The names drivers give the corners of a track. A corner number counted
//! from the line means nothing on the radio; "Spoon" does.
//!
//! Each place begins where the braking for it begins and is given in shares
//! of the lap from the line. Read from laps driven there (the slowest point
//! and the brake points of each corner), not from a map.

/// One named place of a track.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bend {
    pub name: &'static str,
    /// Shares of the lap.
    pub from: f64,
    pub to: f64,
}

const fn bend(name: &'static str, from: f64, to: f64) -> Bend {
    Bend { name, from, to }
}

/// Suzuka Grand Prix, 5.76 km in iRacing. Laps of 2026-11-22/23 (FIA F4).
const SUZUKA: &[Bend] = &[
    bend("1コーナー", 0.120, 0.145),
    bend("2コーナー", 0.145, 0.165),
    bend("S字", 0.165, 0.265),
    bend("逆バンク", 0.265, 0.290),
    bend("ダンロップ", 0.290, 0.350),
    bend("デグナー1つ目", 0.350, 0.405),
    bend("デグナー2つ目", 0.405, 0.440),
    bend("ヘアピン", 0.470, 0.530),
    bend("200R", 0.530, 0.580),
    bend("スプーン", 0.630, 0.720),
    bend("130R", 0.820, 0.890),
    bend("シケイン", 0.900, 0.945),
    bend("最終コーナー", 0.945, 0.990),
];

/// Spa-Francorchamps Grand Prix, 6.93 km in iRacing. Laps of 2026-11-21.
const SPA: &[Bend] = &[
    bend("ラ・ソース", 0.030, 0.080),
    bend("オー・ルージュ", 0.090, 0.150),
    bend("レ・コーム", 0.325, 0.390),
    bend("ブリュッセル", 0.410, 0.455),
    bend("ノーネーム", 0.455, 0.500),
    bend("プーオン", 0.525, 0.580),
    bend("ファニョー", 0.620, 0.660),
    bend("カンパス", 0.660, 0.690),
    bend("スタブロ", 0.690, 0.730),
    bend("ブランシモン", 0.800, 0.860),
    bend("バスストップ", 0.940, 0.990),
];

/// Demo Raceway, the made-up 4.60 km circuit of `--game demo`
/// (`vr-replay`'s `circuit`): its turns are numbered. A turn that
/// follows close on another begins where the one before ends.
const DEMO_RACEWAY: &[Bend] = &[
    bend("T1", 0.185, 0.234),
    bend("T2", 0.277, 0.334),
    bend("T3", 0.344, 0.397),
    bend("T4", 0.397, 0.425),
    bend("T5", 0.555, 0.604),
    bend("T6", 0.669, 0.728),
    bend("T7", 0.728, 0.762),
    bend("T8", 0.762, 0.791),
    bend("T9", 0.813, 0.865),
    bend("T10", 0.952, 0.999),
];

/// The named places of a track, if it is known. `track` is the name the game
/// gives with its layout; the length tells layouts of the same place apart.
/// Names for corners read off the laps, in the order they come.
pub const NUMBERED: [&str; 40] = [
    "T1", "T2", "T3", "T4", "T5", "T6", "T7", "T8", "T9", "T10", "T11", "T12", "T13", "T14", "T15",
    "T16", "T17", "T18", "T19", "T20", "T21", "T22", "T23", "T24", "T25", "T26", "T27", "T28",
    "T29", "T30", "T31", "T32", "T33", "T34", "T35", "T36", "T37", "T38", "T39", "T40",
];

/// Corners of tracks with none written here, read off the laps
/// ([`learn`]): by track and length.
type Learned = Vec<(String, f64, &'static [Bend])>;
static LEARNED: std::sync::RwLock<Learned> = std::sync::RwLock::new(Vec::new());

/// Metres two lengths of one track may differ by: the length is read off
/// the laps.
pub const SAME_LENGTH_M: f64 = 20.0;

/// Keeps the corners of a track read off its laps for [`bends`] to give
/// from now on in this process. The first ones kept for a track stay.
pub fn learn(track: &str, length_m: f64, bends: &[Bend]) -> &'static [Bend] {
    if let Some(known) = learned(track, length_m) {
        return known;
    }
    let mut all = LEARNED.write().unwrap_or_else(|e| e.into_inner());
    let kept: &'static [Bend] = Box::leak(bends.to_vec().into_boxed_slice());
    all.push((slug(track), length_m, kept));
    kept
}

/// Keeps the corners of a track in place of those learnt before: the
/// driver named or joined them, or had them read again.
pub fn relearn(track: &str, length_m: f64, bends: &[Bend]) -> &'static [Bend] {
    let t = slug(track);
    let mut all = LEARNED.write().unwrap_or_else(|e| e.into_inner());
    all.retain(|(name, m, _)| !(*name == t && (m - length_m).abs() < SAME_LENGTH_M));
    let kept: &'static [Bend] = Box::leak(bends.to_vec().into_boxed_slice());
    all.push((t, length_m, kept));
    kept
}

fn learned(track: &str, length_m: f64) -> Option<&'static [Bend]> {
    let t = slug(track);
    let all = LEARNED.read().unwrap_or_else(|e| e.into_inner());
    all.iter()
        .find(|(name, m, _)| *name == t && (m - length_m).abs() < SAME_LENGTH_M)
        .map(|(_, _, b)| *b)
}

/// A track's name as kept: lower case, a `-` for anything not a letter or
/// a digit, runs of them one. "Lime Rock Park - Classic" as a session keeps
/// it and "Lime Rock Park Classic" as the game tells it live are one.
pub fn slug(track: &str) -> String {
    let mut out = String::new();
    for c in track.to_lowercase().chars() {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

/// The file the corners read off a track are kept in, in a folder of them.
pub fn file_name(track: &str, length_m: f64) -> String {
    format!("{}-{}.tsv", slug(track), length_m.round() as i64)
}

/// The track and length a [`file_name`] is for: `None` for another file.
pub fn of_file(name: &str) -> Option<(&str, f64)> {
    let (slug, length) = name.strip_suffix(".tsv")?.rsplit_once('-')?;
    Some((slug, length.parse().ok()?))
}

/// The corners as kept: a line each, name, start and end as shares of the
/// lap.
pub fn to_lines(bends: &[Bend]) -> String {
    bends
        .iter()
        .map(|b| format!("{}\t{:.4}\t{:.4}\n", b.name, b.from, b.to))
        .collect()
}

/// Names given to corners other than [`NUMBERED`], kept once a process.
static NAMES: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());

/// A corner's name for as long as the process runs: one of [`NUMBERED`] or
/// a name the driver gave it, kept once however often it is read.
pub fn named(name: &str) -> &'static str {
    if let Some(n) = NUMBERED.iter().find(|n| **n == name) {
        return n;
    }
    let mut all = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(n) = all.iter().find(|n| **n == name) {
        return n;
    }
    let kept: &'static str = Box::leak(name.to_string().into_boxed_str());
    all.push(kept);
    kept
}

/// The corners of [`to_lines`]; a line that does not read is left out, and
/// a line from `#` is a note (where they were read off).
pub fn from_lines(text: &str) -> Vec<Bend> {
    text.lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let mut f = l.split('\t');
            let name = f.next().map(str::trim).filter(|n| !n.is_empty())?;
            let name = named(name);
            let from = f.next()?.parse().ok()?;
            let to = f.next()?.parse().ok()?;
            Some(Bend { name, from, to })
        })
        .collect()
}

pub fn bends(track: &str, length_m: f64) -> Option<&'static [Bend]> {
    written(track, length_m).or_else(|| learned(track, length_m))
}

/// Whether the corners [`bends`] gives for a track were read off its laps
/// ([`learn`]), not written here.
pub fn read_off(track: &str, length_m: f64) -> bool {
    written(track, length_m).is_none() && learned(track, length_m).is_some()
}

/// The corners written here for a track.
fn written(track: &str, length_m: f64) -> Option<&'static [Bend]> {
    let t = track.to_lowercase();
    let near = |km: f64| (length_m / 1000.0 - km).abs() < 0.12;
    if t.contains("suzuka") && near(5.78) {
        Some(SUZUKA)
    } else if t.contains("spa") && t.contains("francorchamps") && near(6.95) {
        Some(SPA)
    } else if t.contains("demo raceway") && (length_m - 4602.0).abs() < 20.0 {
        // Only the circuit of `--game demo`: the plain synthetic race has
        // the same name on a track of 4.5 km without corners.
        Some(DEMO_RACEWAY)
    } else {
        None
    }
}

/// The corners of a track as the game names it.
pub fn of_track(t: &vr_core::TrackInfo) -> Option<&'static [Bend]> {
    let name = format!("{} {}", t.name, t.config.as_deref().unwrap_or_default());
    bends(&name, t.length_m?)
}

/// The last corner driven through before a share of the lap: one that ended
/// there or before, over the line from the end of the lap before.
pub fn last_before(bends: &[Bend], at: f64) -> Option<&'static str> {
    let at = at.rem_euclid(1.0);
    bends
        .iter()
        .filter(|b| b.to <= at)
        .max_by(|a, b| a.to.total_cmp(&b.to))
        .or_else(|| bends.iter().max_by(|a, b| a.to.total_cmp(&b.to)))
        .map(|b| b.name)
}

/// The place at a share of the lap.
pub fn name_at(bends: &[Bend], at: f64) -> Option<&'static str> {
    bends
        .iter()
        .find(|b| (b.from..b.to).contains(&at.rem_euclid(1.0)))
        .map(|b| b.name)
}

/// The corners within a stretch of the lap, the most of it first: two at the
/// most, or the nearest one when none lies in it.
pub fn names_in(bends: &[Bend], from: f64, to: f64) -> Option<String> {
    let mut within: Vec<(f64, &str)> = bends
        .iter()
        .map(|b| (b.to.min(to) - b.from.max(from), b.name))
        .filter(|(o, _)| *o > 0.0)
        .collect();
    within.sort_by(|a, b| b.0.total_cmp(&a.0));
    if within.is_empty() {
        let mid = (from + to) / 2.0;
        let near = bends.iter().min_by(|a, b| {
            let d = |x: &Bend| (x.from - mid).abs().min((x.to - mid).abs());
            d(a).total_cmp(&d(b))
        })?;
        return Some(format!("{}付近", near.name));
    }
    Some(
        within
            .iter()
            .take(2)
            .map(|(_, n)| *n)
            .collect::<Vec<_>>()
            .join("・"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_corner_just_driven() {
        let s = bends("Suzuka International Racing Course - Grand Prix", 5756.5).unwrap();
        // In Spoon: the last one done is 200R.
        assert_eq!(name_at(s, 0.66), Some("スプーン"));
        assert_eq!(last_before(s, 0.66), Some("200R"));
        // Out of Spoon, towards 130R.
        assert_eq!(last_before(s, 0.75), Some("スプーン"));
        assert_eq!(last_before(s, 0.72), Some("スプーン"));
        // Over the line: the last corner of the lap before.
        assert_eq!(last_before(s, 0.05), Some("最終コーナー"));
        assert_eq!(last_before(&[], 0.5), None);
    }

    #[test]
    fn stretches_are_named_by_their_corners() {
        let s = bends("Suzuka International Racing Course - Grand Prix", 5756.5).unwrap();
        // Mostly the S curves, a little of the second corner.
        assert_eq!(names_in(s, 0.15, 0.20).as_deref(), Some("S字・2コーナー"));
        assert_eq!(names_in(s, 0.25, 0.30).as_deref(), Some("逆バンク・S字"));
        assert_eq!(names_in(s, 0.65, 0.70).as_deref(), Some("スプーン"));
        // Between corners: the nearest one.
        assert_eq!(names_in(s, 0.76, 0.80).as_deref(), Some("130R付近"));
        assert_eq!(names_in(&[], 0.1, 0.2), None);
    }

    #[test]
    fn corners_read_off_the_laps_are_kept_by_track_and_length() {
        let track = "Learned Test Ring";
        assert!(bends(track, 3000.0).is_none());
        let read = [bend("T1", 0.1, 0.2), bend("T2", 0.5, 0.6)];
        assert_eq!(learn(track, 3000.0, &read), &read[..]);
        // Within the margin of the length, any case: the same track.
        assert_eq!(bends("learned test ring", 3019.9), Some(&read[..]));
        assert_eq!(bends(track, 2980.1), Some(&read[..]));
        assert!(bends(track, 3020.0).is_none());
        assert!(bends(track, 2980.0).is_none());
        // The first kept stay.
        let other = [bend("T1", 0.3, 0.4)];
        assert_eq!(learn(track, 3005.0, &other), &read[..]);
        assert_eq!(learn("Learned Test Oval", 3000.0, &other), &other[..]);
        // Written ones come first.
        assert_eq!(learn("Suzuka", 5780.0, &other), &other[..]);
        assert_eq!(bends("Suzuka", 5780.0), Some(SUZUKA));
        assert!(!read_off("Suzuka", 5780.0));
        assert!(read_off(track, 3000.0));
        assert!(!read_off("Learned Test Nowhere", 3000.0));
        assert_eq!(NUMBERED[0], "T1");
        assert_eq!(NUMBERED[39], "T40");
    }

    #[test]
    fn corners_read_off_are_kept_as_lines_in_a_file_a_track() {
        let b = [bend("T1", 0.1, 0.2), bend("T2", 0.55, 0.625)];
        let text = to_lines(&b);
        assert_eq!(text, "T1\t0.1000\t0.2000\nT2\t0.5500\t0.6250\n");
        assert_eq!(from_lines(&text), b);
        assert_eq!(
            from_lines("\t0.1\t0.2\nT3\tx\t0.2\nT4\t0.1\nT5\t0.3\t0.4\nT6\t0.5\tx"),
            [bend("T5", 0.3, 0.4)]
        );
        // A note is no corner, nor a name kept.
        assert_eq!(
            from_lines("# T7\t0.1\t0.2\nT5\t0.3\t0.4"),
            [bend("T5", 0.3, 0.4)]
        );
        // A name the driver gave, kept once.
        let given = from_lines("Eau Rouge\t0.1\t0.2\n");
        assert_eq!(given, [bend("Eau Rouge", 0.1, 0.2)]);
        assert!(std::ptr::eq(given[0].name, named("Eau Rouge")));
        assert_eq!(named("T3"), "T3");
        assert!(!NAMES.lock().unwrap().contains(&"T3"), "numbered: not kept");
        assert_eq!(slug("Lime Rock Park - Classic"), "lime-rock-park-classic");
        assert_eq!(slug("  Lime Rock Park Classic! "), "lime-rock-park-classic");
        assert_eq!(slug("Nürburgring"), "nürburgring");
        assert_eq!(
            file_name("Lime Rock Park - Classic", 2459.6),
            "lime-rock-park-classic-2460.tsv"
        );
        assert_eq!(
            of_file("lime-rock-park-classic-2460.tsv"),
            Some(("lime-rock-park-classic", 2460.0))
        );
        assert_eq!(of_file("lime-2460.txt"), None);
        assert_eq!(of_file("lime-x.tsv"), None);
        assert_eq!(of_file("lime.tsv"), None);
        // Kept under one spelling, found under the other.
        let read = [bend("T1", 0.2, 0.3)];
        learn("Slug Park - Full", 2000.0, &read);
        assert_eq!(bends("Slug Park Full", 2000.0), Some(&read[..]));
        // Named again: the new ones from then on, the length within reach.
        let named = [bend("Hairpin", 0.2, 0.3)];
        relearn("Slug Park Full", 2010.0, &named);
        assert_eq!(bends("Slug Park - Full", 2000.0), Some(&named[..]));
        // Another length of the track is another layout, kept apart.
        relearn("Slug Park Full", 2500.0, &read);
        assert_eq!(bends("Slug Park - Full", 2000.0), Some(&named[..]));
        assert_eq!(bends("Slug Park - Full", 2490.0), Some(&read[..]));
        // Exactly SAME_LENGTH_M off is another layout too: the one at
        // 2500 m stays.
        relearn("Slug Park Full", 2500.0 + SAME_LENGTH_M, &named);
        assert_eq!(bends("Slug Park - Full", 2500.0), Some(&read[..]));
    }

    #[test]
    fn known_tracks_have_names() {
        let suzuka = bends("Suzuka International Racing Course - Grand Prix", 5756.5).unwrap();
        // The slowest points of a lap there.
        assert_eq!(name_at(suzuka, 0.505), Some("ヘアピン"));
        assert_eq!(name_at(suzuka, 0.684), Some("スプーン"));
        assert_eq!(name_at(suzuka, 0.933), Some("シケイン"));
        assert_eq!(name_at(suzuka, 1.13), Some("1コーナー"));
        // Straights have no name.
        assert_eq!(name_at(suzuka, 0.05), None);
        let spa = bends("Circuit de Spa-Francorchamps - Grand Prix Pits", 6932.6).unwrap();
        assert_eq!(name_at(spa, 0.056), Some("ラ・ソース"));
        assert_eq!(name_at(spa, 0.974), Some("バスストップ"));
        // Other layouts, other tracks.
        assert_eq!(
            bends("Suzuka International Racing Course - East", 2243.0),
            None
        );
        assert_eq!(bends("Suzuka", 5650.0), None);
        assert!(bends("Suzuka", 5900.0).is_none());
        assert!(bends("Monza", 5793.0).is_none());
        assert!(bends("Spa", 6950.0).is_none());
        assert_eq!(
            bends("Demo Raceway GP", 4602.0).map(|b| b[0].name),
            Some("T1")
        );
        assert!(bends("Demo Raceway GP", 4582.0).is_none(), "20 m off");
        assert!(bends("Demo Raceway GP", 4582.5).is_some());
        assert!(
            bends("Demo Raceway GP", 4500.0).is_none(),
            "the plain synthetic race"
        );
    }

    #[test]
    fn places_follow_each_other() {
        for b in [SUZUKA, SPA] {
            for w in b.windows(2) {
                assert!(w[0].from < w[0].to && w[0].to <= w[1].from, "{w:?}");
            }
        }
    }
}
