//! The panels of the AI dashboard that draw laps: what each needs, and the
//! laps put on one distance for it. The board itself (surfaces, their
//! components and data) is [`vr_lab::board`]; this holds what the studio
//! adds to it, the telemetry.

use std::collections::HashMap;
use std::sync::Arc;

use iced::widget::canvas::Cache;
use vr_lab::board::{Board, LapRef, Node, Surface};
use vr_lab::compare::{self, Overlay, SegmentRow};
use vr_lab::lap::LapData;
use vr_lab::math::Definition;

use super::{BrakePlot, CloneWithout, Key, LapRow};
use crate::graph::Interaction;
use crate::map;

/// A component that draws laps: its surface and its id.
pub type PanelId = (String, String);

/// The laps of one panel on one distance, and where it is looking.
pub struct LapPanel {
    /// The component it was made for: made again when that changes.
    pub node: Node,
    pub keys: Vec<Key>,
    pub names: Vec<String>,
    /// Each lap's color, the same in every panel and tab.
    pub colors: Vec<iced::Color>,
    pub overlay: Overlay,
    /// Each lap behind the first at each distance.
    pub delta: Vec<Vec<f64>>,
    pub line: map::Line,
    /// Corner by corner against the first lap.
    pub rows: Vec<SegmentRow>,
    pub length: f64,
    pub window: (f64, f64),
    pub cursor: Option<f64>,
    pub cache: Cache,
    /// The stops of the laps, for the brake components; empty for others.
    pub brakes: Vec<(vr_lab::brake::Zone, BrakePlot)>,
    /// The exits after them, for the exit component; empty for others.
    pub exits: Vec<(vr_lab::exit::Exit, BrakePlot)>,
    pub balance: Option<vr_lab::balance::Balance>,
    pub lines: Vec<vr_lab::line::CornerLine>,
    pub tyres: Vec<vr_lab::tyres::LapTyres>,
    pub platform: Option<vr_lab::platform::Platform>,
    /// The changes up, for the shifts component; `None` for others.
    pub gearing: Option<vr_lab::shift::Shifts>,
    /// The track coloured by what each stretch costs over the run, for the
    /// loss map; empty for others.
    pub heat: Vec<(f64, f64, iced::Color)>,
    /// The corners by name at their middles, for a LossMap's track.
    pub labels: Vec<(String, f64)>,
}

impl LapPanel {
    /// Hover, zoom, pan and reset, as on the main graphs.
    pub fn interact(&mut self, i: Interaction) {
        match i {
            Interaction::Hover(m) => {
                self.cursor = m;
                return;
            }
            Interaction::Zoom { at, factor } => {
                let (a, b) = self.window;
                self.set_window(at - (at - a) * factor, at + (b - at) * factor);
            }
            Interaction::Pan(dm) => {
                let (a, b) = self.window;
                self.set_window(a + dm, b + dm);
            }
            Interaction::Reset => self.set_window(0.0, self.length),
            // A panel's strips are the answer's: none is taken off.
            Interaction::Remove(_) => return,
        }
        self.cache.clear();
    }

    pub fn set_window(&mut self, a: f64, b: f64) {
        let span = (b - a).clamp(20.0f64.min(self.length), self.length);
        let a = a.clamp(0.0, (self.length - span).max(0.0));
        self.window = (a, a + span);
    }

    /// The points of `x` against `y` in the window, a series per lap.
    pub fn points(&self, x: &str, y: &str) -> Vec<Vec<(f64, f64)>> {
        let g = &self.overlay.grid;
        let lo = g.partition_point(|m| *m < self.window.0);
        let hi = g.partition_point(|m| *m <= self.window.1).max(lo);
        self.overlay
            .laps
            .iter()
            .map(|l| {
                let (Some(xs), Some(ys)) = (l.channels.get(x), l.channels.get(y)) else {
                    return Vec::new();
                };
                xs[lo.min(xs.len())..hi.min(xs.len())]
                    .iter()
                    .zip(&ys[lo.min(ys.len())..hi.min(ys.len())])
                    .filter(|(x, y)| x.is_finite() && y.is_finite())
                    .map(|(x, y)| (*x, *y))
                    .collect()
            })
            .collect()
    }
}

/// One lap's line of a Measure: its name, its value, and how far from
/// the first lap it is, with whether that is a gain (time only: for other
/// numbers more is not plainly better or worse).
#[derive(Debug, Clone, PartialEq)]
pub struct Measured {
    pub name: String,
    pub value: String,
    pub against: Option<(String, Option<f64>)>,
}

/// What a Measure shows for its panel: a line per lap, the laps after the
/// first against it. Empty for any other component.
pub fn measured(node: &Node, p: &LapPanel) -> Vec<Measured> {
    let Node::Measure {
        stat,
        channel,
        window: (a, b),
        ..
    } = node
    else {
        return Vec::new();
    };
    let time = stat == "time";
    let unit = match channel {
        Some(c) if !time => vr_lab::channels::info(c).unit,
        _ => "s",
    };
    // As every other screen gives them: speeds whole, times to the
    // thousandth.
    let digits = if time {
        3
    } else if unit == "km/h" {
        0
    } else {
        1
    };
    let values: Vec<Option<f64>> = (0..p.names.len())
        .map(|i| {
            (a < b)
                .then(|| compare::over(&p.overlay, i, (*a, *b), stat, channel.as_deref()))
                .flatten()
        })
        .collect();
    p.names
        .iter()
        .zip(&values)
        .enumerate()
        .map(|(i, (name, v))| Measured {
            name: name.clone(),
            value: v.map_or_else(|| "--".to_string(), |v| format!("{v:.digits$} {unit}")),
            against: match (i, values[0], v) {
                (1.., Some(first), Some(v)) => {
                    let d = v - first;
                    let said = crate::num::signed_to(d, digits);
                    // A speed the same as the first's says nothing more
                    // beside it; a time the same is still a result.
                    let same = !said.starts_with(['+', '-']);
                    (time || !same).then(|| (format!("{said} {unit}"), time.then_some(d)))
                }
                _ => None,
            },
        })
        .collect()
}

/// A Histogram's bands for its panel, over its own window (the whole lap
/// when it has none): each band's range as shown, and each lap's share of
/// time in it. None for any other component or a channel no lap has.
pub fn bands(node: &Node, p: &LapPanel) -> Option<(Vec<String>, Vec<Vec<f64>>)> {
    let Node::Histogram {
        channel,
        bins,
        window,
        ..
    } = node
    else {
        return None;
    };
    let (a, b) = window.unwrap_or((0.0, p.length));
    let bins = bins.unwrap_or(10).clamp(2, 40);
    let window = (a.min(b), a.max(b));
    let (edges, shares) = if pedal(channel) {
        compare::pedal_histogram(&p.overlay, window, channel, bins)?
    } else {
        compare::histogram(&p.overlay, window, channel, bins)?
    };
    let fine = edges
        .get(1)
        .zip(edges.first())
        .is_some_and(|(b, a)| b - a < 1.0);
    let digits = if fine { 2 } else { 0 };
    let labels = edges
        .windows(2)
        .map(|e| format!("{:.digits$}〜{:.digits$}", e[0], e[1]))
        .collect();
    Some((labels, shares))
}

/// A pedal: its histogram is of the time it is pressed.
pub fn pedal(channel: &str) -> bool {
    matches!(channel, "brake_pct" | "throttle_pct" | "clutch_pct")
}

/// The laps of a histogram differ by less than [`ALIKE`] in every band:
/// one set of bars says it all.
pub fn alike(shares: &[Vec<f64>]) -> bool {
    let Some(first) = shares.first() else {
        return false;
    };
    shares.len() > 1
        && shares.iter().all(|lap| {
            lap.len() == first.len() && lap.iter().zip(first).all(|(a, b)| (a - b).abs() < ALIKE)
        })
}

/// One percentage point of the time.
pub const ALIKE: f64 = 0.01;

/// The setup lines a SetupDiff shows: the items that moved, or all of
/// them with `all`. Empty for any other component.
pub fn setup_shown(
    node: &Node,
    rows: Vec<vr_lab::setup::SetupRow>,
) -> Vec<vr_lab::setup::SetupRow> {
    match node {
        Node::SetupDiff { all } => rows
            .into_iter()
            .filter(|r| *all || r.before.is_some())
            .collect(),
        _ => Vec::new(),
    }
}

/// The lap an answer names, in the session open: `best` is its fastest
/// lap that counts for pace, as on every screen.
pub fn key_of(r: &LapRef, session: &str, laps: &[LapRow]) -> Option<Key> {
    let (session, lap) = match r {
        LapRef::Lap(n) => (session.to_string(), laps.iter().find(|l| l.lap == *n)?.lap),
        LapRef::Of(s, n) => (s.clone(), *n),
        LapRef::Best => (
            session.to_string(),
            vr_lab::board::best(laps.iter().map(|l| (l.lap, l.time_s, l.clean)))?,
        ),
    };
    Some(Key { session, lap })
}

/// A lap as the screen names it: `L5` in the session open, `20261211 L1`
/// in another.
pub fn lap_name(k: &Key, session: &str) -> String {
    if k.session == session {
        format!("L{}", k.lap)
    } else {
        format!("{} L{}", &k.session[..8.min(k.session.len())], k.lap)
    }
}

/// The channels a component draws.
fn channels(node: &Node) -> Vec<String> {
    match node {
        Node::LapGraph { channels, .. } => channels.clone(),
        Node::Scatter { x, y, .. } => vec![x.clone(), y.clone()],
        Node::Measure { channel, .. } => channel.iter().cloned().collect(),
        Node::Histogram { channel, .. } => vec![channel.clone()],
        _ => Vec::new(),
    }
}

fn window(node: &Node) -> Option<(f64, f64)> {
    match node {
        Node::LapGraph { window, .. }
        | Node::Scatter { window, .. }
        | Node::TrackMap { window, .. }
        | Node::Histogram { window, .. } => *window,
        Node::Measure { window, .. } => Some(*window),
        _ => None,
    }
}

/// Where an answer looks, to open in the graphs: the laps and window of
/// its lap graph, else of the first part with a window.
pub fn focus_of(s: &Surface) -> Option<(Vec<String>, (f64, f64))> {
    let graph = s
        .components
        .values()
        .find(|n| matches!(n, Node::LapGraph { .. }) && window(n).is_some());
    let node = graph.or_else(|| {
        s.components
            .values()
            .find(|n| !n.laps().is_empty() && window(n).is_some())
    })?;
    Some((node.laps().to_vec(), window(node)?))
}

/// What to try next run: the call to action of the answer to the last
/// question `asked`, else of the newest answer that has one; a warning is
/// not one.
pub fn next_run(board: &Board, asked: &str) -> Option<String> {
    let todo = |s: &vr_lab::board::Surface| {
        s.components.values().find_map(|n| match n {
            Node::Callout { text, tone } if tone.as_deref() != Some("warning") => {
                Some(s.text(text)).filter(|t| !t.is_empty())
            }
            _ => None,
        })
    };
    board
        .surfaces
        .iter()
        .filter(|s| !asked.is_empty() && s.question.as_deref() == Some(asked))
        .find_map(todo)
        .or_else(|| board.surfaces.iter().rev().find_map(todo))
}

/// What to try, without the label the screen puts before it:
/// `次の走行: T5 を 2 m 奥へ` reads `T5 を 2 m 奥へ`.
pub fn todo_text(said: &str) -> String {
    let t = said.trim();
    t.strip_prefix("次の走行")
        .map_or(t, |rest| rest.trim_start_matches([':', '：', ' ', '　']))
        .to_string()
}

/// What the data says and what the AI guesses, apart: `…落ちています。
/// 推測: タイヤ温度は…` is the fact, and the guess without its label.
pub fn split_guess(said: &str) -> (String, Option<String>) {
    let at = ["推測:", "推測："]
        .iter()
        .filter_map(|l| said.find(l).map(|i| (i, l.len())))
        .min();
    match at {
        Some((i, n)) => {
            let guess = said[i + n..].trim_matches([' ', '　']);
            (
                said[..i].trim_end().to_string(),
                Some(guess.to_string()).filter(|g| !g.is_empty()),
            )
        }
        None => (said.to_string(), None),
    }
}

/// The turns by name at their middles: not the stretches before them nor
/// the start straight, which a map names by the turns around them.
pub fn corner_labels(rows: &[SegmentRow]) -> Vec<(String, f64)> {
    rows.iter()
        .filter(|r| {
            vr_lab::compare::straight_into(&r.segment.name).is_none()
                && r.segment.name != vr_server::lake::START_STRAIGHT
        })
        .map(|r| {
            (
                r.segment.name.clone(),
                (r.segment.from_m + r.segment.to_m) / 2.0,
            )
        })
        .collect()
}

/// Each stretch in the red of what it costs a lap on average, the
/// costliest full; a stretch that costs nothing is left as the track.
pub fn heat(losses: &[compare::Loss]) -> Vec<(f64, f64, iced::Color)> {
    let most = losses.iter().map(|l| l.mean_s).fold(0.0, f64::max);
    if most <= 0.0 {
        return Vec::new();
    }
    losses
        .iter()
        .filter(|l| l.mean_s > 0.0)
        .map(|l| {
            let a = (0.15 + 0.85 * l.mean_s / most) as f32;
            let c = iced::Color {
                a,
                ..crate::palette::LOSS
            };
            (l.segment.from_m, l.segment.to_m, c)
        })
        .collect()
}

/// Every lap panel of the board, with the laps it names (`None` where a
/// name is wrong or names no lap).
pub fn wanted(
    board: &Board,
    session: &str,
    laps: &[LapRow],
) -> Vec<(PanelId, Result<Vec<Key>, String>)> {
    let mut out = Vec::new();
    for s in &board.surfaces {
        for (id, node) in &s.components {
            if matches!(node, Node::LossMap { laps } if laps.is_empty()) {
                // Every lap that counts for pace: the run, not a pick.
                let keys: Vec<Key> = laps
                    .iter()
                    .filter(|l| l.clean)
                    .map(|l| Key {
                        session: session.to_string(),
                        lap: l.lap,
                    })
                    .collect();
                let keys = if keys.len() < 2 {
                    Err("有効周が 2 周ありません".to_string())
                } else {
                    Ok(keys)
                };
                out.push(((s.id.clone(), id.clone()), keys));
                continue;
            }
            if node.laps().is_empty() {
                continue;
            }
            let keys = node
                .laps()
                .iter()
                .map(|name| {
                    let r = vr_lab::board::lap_ref(name)?;
                    key_of(&r, session, laps).ok_or_else(|| format!("{name}: no such lap"))
                })
                .collect();
            out.push(((s.id.clone(), id.clone()), keys));
        }
    }
    out
}

/// The lap-time panels of the board.
pub fn lap_times(board: &Board) -> Vec<PanelId> {
    board
        .surfaces
        .iter()
        .flat_map(|s| {
            s.components
                .iter()
                .filter(|(_, n)| matches!(n, Node::LapTimes {}))
                .map(|(id, _)| (s.id.clone(), id.clone()))
        })
        .collect()
}

/// The panel of a component from its laps, every one loaded.
pub fn panel(
    node: &Node,
    keys: Vec<Key>,
    data: &HashMap<Key, Arc<LapData>>,
    math: &[Definition],
    session: &str,
    track: Option<&str>,
    pool: Option<&[vr_engine::LapTrace]>,
) -> Result<LapPanel, String> {
    let want = channels(node);
    let need: Vec<&str> = want.iter().map(String::as_str).collect();
    let math = &vr_lab::math::reached(&need, math);
    let raw = vr_lab::math::needs(&need, math);
    let mut laps = Vec::new();
    for k in &keys {
        let d = data
            .get(k)
            .ok_or_else(|| format!("L{} not loaded", k.lap))?;
        let mut l = d.clone_without_channels();
        for c in &raw {
            if let Some(v) = d.channels.get(c) {
                l.channels.insert(c.clone(), v.clone());
            }
        }
        vr_lab::math::apply(&mut l, math)?;
        laps.push(l);
    }
    let first = &data[keys.first().ok_or("no laps")?];
    let line = map::Line {
        distance: first.distance.clone(),
        x: first.x.clone(),
        y: first.y.clone(),
    };
    let overlay = compare::overlay(&laps, 1.0);
    let delta = overlay
        .laps
        .iter()
        .map(|l| compare::delta(&overlay.laps[0], l))
        .collect();
    let length = overlay.grid.last().copied().unwrap_or(1.0).max(1.0);
    let segments = compare::segments(track, first.length_m);
    let rows = compare::by_segment(&overlay, &segments, 0);
    let super::Corners {
        stops: brakes,
        exits,
        balance,
        lines,
    } = if matches!(
        node,
        Node::BrakeStop { .. }
            | Node::BrakeBalance { .. }
            | Node::CornerExit { .. }
            | Node::Understeer { .. }
            | Node::CornerLine { .. }
    ) {
        let all: Vec<&LapData> = keys.iter().map(|k| data[k].as_ref()).collect();
        super::corners(&all, &segments)
    } else {
        super::Corners::default()
    };
    let all: Vec<&LapData> = keys.iter().map(|k| data[k].as_ref()).collect();
    let tyres = if matches!(node, Node::TyreWindow { .. }) {
        vr_lab::tyres::tyres(&all)
    } else {
        Vec::new()
    };
    let platform = if matches!(node, Node::Platform { .. }) {
        vr_lab::platform::platform(&all)
    } else {
        None
    };
    let gearing = if matches!(node, Node::Shifts { .. }) {
        let pool = pool.map(|t| (session, t));
        vr_lab::shift::gearing(&all, usize::from(all.len() > 1), pool)
    } else {
        None
    };
    let names = keys.iter().map(|k| lap_name(k, session)).collect();
    let (heat, labels) = if matches!(node, Node::LossMap { .. }) {
        (heat(&compare::losses(&rows)), corner_labels(&rows))
    } else {
        (Vec::new(), Vec::new())
    };
    let mut p = LapPanel {
        node: node.clone(),
        keys,
        names,
        colors: Vec::new(),
        overlay,
        delta,
        line,
        rows,
        length,
        window: (0.0, length),
        cursor: None,
        cache: Cache::new(),
        brakes,
        exits,
        balance,
        lines,
        tyres,
        platform,
        gearing,
        heat,
        labels,
    };
    if let Some((a, b)) = window(node) {
        p.set_window(a.min(b), a.max(b));
    }
    Ok(p)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use serde_json::json;
    use vr_lab::lap::Source;

    #[test]
    fn a_map_names_the_turns_alone() {
        let row = |name: &str, from_m: f64| SegmentRow {
            segment: compare::Segment {
                name: name.into(),
                from_m,
                to_m: from_m + 100.0,
            },
            laps: vec![],
        };
        let rows = [
            row("T1 手前", 0.0),
            row("T1", 100.0),
            row(vr_server::lake::START_STRAIGHT, 200.0),
        ];
        assert_eq!(corner_labels(&rows), [("T1".to_string(), 150.0)]);
    }

    #[test]
    fn the_track_is_as_red_as_a_stretch_costs() {
        let loss = |name: &str, from_m, mean_s| compare::Loss {
            segment: compare::Segment {
                name: name.into(),
                from_m,
                to_m: from_m + 100.0,
            },
            laps: vec![],
            mean_s,
            spread_s: 0.0,
        };
        let h = heat(&[
            loss("T1", 0.0, 0.2),
            loss("T2", 100.0, 0.1),
            loss("T3", 200.0, 0.0),
        ]);
        assert_eq!(h.len(), 2, "a stretch that costs nothing stays the track");
        assert_eq!((h[0].0, h[0].1, h[0].2.a), (0.0, 100.0, 1.0));
        assert_eq!((h[1].0, h[1].1), (100.0, 200.0));
        assert!((h[1].2.a - 0.575).abs() < 1e-6, "{}", h[1].2.a);
        assert_eq!(h[0].2.r, crate::palette::LOSS.r);
        assert!(heat(&[loss("T1", 0.0, 0.0)]).is_empty());
        assert!(heat(&[]).is_empty());
    }

    fn row(lap: i32, t: Option<f64>, pit: bool, invalid: bool) -> LapRow {
        LapRow {
            lap,
            time_s: t,
            pit,
            invalid,
            clean: t.is_some() && !pit && !invalid,
            first: false,
        }
    }

    #[test]
    fn laps_are_found_by_name() {
        let laps = [
            row(1, Some(89.0), true, false),
            row(2, Some(89.5), false, true),
            row(3, Some(90.0), false, false),
            row(4, Some(89.9), false, false),
            row(5, None, false, false),
        ];
        let key = |r| key_of(&r, "s", &laps).map(|k| (k.session, k.lap));
        assert_eq!(key(LapRef::Best), Some(("s".into(), 4)));
        assert_eq!(key(LapRef::Lap(2)), Some(("s".into(), 2)));
        assert_eq!(key(LapRef::Lap(6)), None, "not a lap of the session");
        assert_eq!(key(LapRef::Of("o".into(), 7)), Some(("o".into(), 7)));
        assert_eq!(key_of(&LapRef::Best, "s", &laps[..2]), None);
    }

    fn lap(n: i32, speed: f64) -> LapData {
        LapData {
            session: "s".into(),
            lap: n,
            time_s: Some(10.0 + f64::from(n)),
            length_m: 300.0,
            source: Source::Lake,
            time: vec![0.0, 5.0, 10.0, 15.0],
            channels: BTreeMap::from([
                ("speed_kmh".into(), vec![speed; 4]),
                ("brake_pct".into(), vec![0.0, 50.0, 100.0, 0.0]),
            ]),
            distance: vec![0.0, 100.0, 200.0, 300.0],
            x: vec![0.0, 1.0, 2.0, 3.0],
            y: vec![0.0; 4],
        }
    }

    fn board(components: serde_json::Value) -> Board {
        let mut b = Board::default();
        for m in [
            json!({"version": "1.0", "createSurface": {"surfaceId": "a"}}),
            json!({"version": "1.0", "updateComponents": {"surfaceId": "a", "components": components}}),
        ] {
            b.apply(serde_json::from_value(m).unwrap()).unwrap();
        }
        b
    }

    #[test]
    fn an_answer_opens_in_the_graphs_and_says_what_to_try() {
        // The lap graph first, whatever its id; else the first part with
        // laps and a window; a part without a window says nothing.
        let b = board(json!([
            {"id": "a", "component": "Measure", "label": "T", "laps": ["L3"], "stat": "time", "window": [10.0, 20.0]},
            {"id": "z", "component": "LapGraph", "laps": ["best", "L2"], "channels": ["speed_kmh"], "window": [100.0, 200.0]},
            {"id": "c", "component": "Callout", "text": "T5 で 2 m 奥まで", "tone": "warning"}
        ]));
        let s = &b.surfaces[0];
        assert_eq!(
            focus_of(s),
            Some((vec!["best".to_string(), "L2".to_string()], (100.0, 200.0)))
        );
        assert_eq!(next_run(&b, ""), None, "a warning is not a thing to try");
        let b = board(json!([
            {"id": "g", "component": "LapGraph", "laps": ["L1"], "channels": ["speed_kmh"]},
            {"id": "m", "component": "TrackMap", "laps": ["L4"], "window": [5.0, 6.0]},
            {"id": "c", "component": "Callout", "text": "T1 を 3 m 奥へ"}
        ]));
        assert_eq!(
            focus_of(&b.surfaces[0]),
            Some((vec!["L4".to_string()], (5.0, 6.0)))
        );
        assert_eq!(next_run(&b, "").as_deref(), Some("T1 を 3 m 奥へ"));
        let b = board(json!([
            {"id": "g", "component": "LapGraph", "laps": ["L1"], "channels": ["speed_kmh"]},
            {"id": "c", "component": "Callout", "text": "", "tone": "action"}
        ]));
        assert_eq!(focus_of(&b.surfaces[0]), None);
        assert_eq!(next_run(&b, ""), None, "nothing written is nothing to try");
        // The newest answer's: the last surface first.
        let mut b = board(json!([{"id": "c", "component": "Callout", "text": "古い"}]));
        for m in [
            json!({"version": "1.0", "createSurface": {"surfaceId": "n"}}),
            json!({"version": "1.0", "updateComponents": {"surfaceId": "n", "components": [
                {"id": "c", "component": "Callout", "text": "新しい", "tone": "action"}
            ]}}),
        ] {
            b.apply(serde_json::from_value(m).unwrap()).unwrap();
        }
        assert_eq!(next_run(&b, "").as_deref(), Some("新しい"));
        // The answer to the last question, wherever it sits.
        b.surfaces[0].question = Some("前の質問".into());
        assert_eq!(next_run(&b, "前の質問").as_deref(), Some("古い"));
        assert_eq!(next_run(&b, "別の質問").as_deref(), Some("新しい"));
        b.surfaces[0].question = Some(String::new());
        assert_eq!(next_run(&b, "").as_deref(), Some("新しい"));
        b.surfaces.reverse();
        assert_eq!(next_run(&b, "").as_deref(), Some("古い"));
        assert_eq!(todo_text(" 次の走行: T5 を 2 m 奥へ"), "T5 を 2 m 奥へ");
        assert_eq!(todo_text("次の走行：　T5"), "T5");
        assert_eq!(todo_text("T5 は次の走行で"), "T5 は次の走行で");
        let one = vec![0.5, 0.5];
        assert!(alike(&[one.clone(), vec![0.509, 0.491]]));
        assert!(!alike(&[one.clone(), vec![0.51, 0.49]]), "a point apart");
        assert!(!alike(&[one.clone(), vec![0.49, 0.51]]), "either way");
        assert!(
            !alike(std::slice::from_ref(&one)),
            "one lap: nothing to compare"
        );
        assert!(!alike(&[]));
        assert!(!alike(&[vec![0.01], vec![0.0]]), "a point exactly");
        assert!(!alike(&[one.clone(), vec![0.5]]), "other bands");
        assert!(
            !alike(&[one.clone(), one.clone(), vec![0.6, 0.4]]),
            "every lap"
        );
        assert_eq!(
            split_guess("落ちています。 推測: タイヤは安定"),
            ("落ちています。".into(), Some("タイヤは安定".into()))
        );
        assert_eq!(
            split_guess("推測：　路面"),
            (String::new(), Some("路面".into()))
        );
        assert_eq!(split_guess("ただの文"), ("ただの文".into(), None));
        assert_eq!(split_guess("文。推測: "), ("文。".into(), None));
        assert_eq!(
            split_guess("a 推測：b 推測: c"),
            ("a".into(), Some("b 推測: c".into())),
            "the first label"
        );
    }

    #[test]
    fn panels_name_their_laps_and_draw_them() {
        let b = board(json!([
            {"id": "root", "component": "Column", "children": ["g", "s", "m"]},
            {"id": "g", "component": "LapGraph", "laps": ["L1", "L2"], "channels": ["speed_kmh", "v"], "window": [250.0, 50.0]},
            {"id": "s", "component": "Scatter", "laps": ["L1", "x"], "x": "speed_kmh", "y": "brake_pct"},
            {"id": "m", "component": "TrackMap", "laps": ["L9"]}
        ]));
        let laps = [
            row(1, Some(11.0), false, false),
            row(2, Some(12.0), false, false),
        ];
        let want = wanted(&b, "s", &laps);
        let ids: Vec<&str> = want.iter().map(|((_, id), _)| id.as_str()).collect();
        assert_eq!(ids, ["g", "m", "s"]);
        // The loss map reads every lap that counts, two at least.
        let losses = board(json!([{"id": "root", "component": "LossMap"}]));
        let keys = |laps: &[LapRow]| wanted(&losses, "s", laps)[0].1.clone();
        let two: Vec<i32> = keys(&laps).unwrap().iter().map(|k| k.lap).collect();
        assert_eq!(two, [1, 2]);
        assert_eq!(
            keys(&[laps[0].clone(), row(2, Some(12.0), true, false)]),
            Err("有効周が 2 周ありません".to_string())
        );
        let three = [
            laps[0].clone(),
            laps[1].clone(),
            row(3, Some(13.0), false, false),
        ];
        assert_eq!(keys(&three).unwrap().len(), 3);
        assert!(lap_times(&b).is_empty());
        let t = board(json!([{"id": "root", "component": "LapTimes"}]));
        assert_eq!(lap_times(&t), [("a".to_string(), "root".to_string())]);
        assert_eq!(want[1].1, Err("L9: no such lap".to_string()));
        assert!(want[2].1.as_ref().unwrap_err().starts_with("x: not a lap"));
        let keys = want[0].1.clone().unwrap();
        let data: HashMap<Key, Arc<LapData>> = keys
            .iter()
            .map(|k| (k.clone(), Arc::new(lap(k.lap, 100.0 * f64::from(k.lap)))))
            .collect();
        let math = vr_lab::math::definitions(&["v = speed_kmh * 2".to_string()]).unwrap();
        let node = &b.surfaces[0].components["g"];
        let mut p = panel(node, keys.clone(), &data, &math, "s", None, None).unwrap();
        assert_eq!(p.names, ["L1", "L2"]);
        assert_eq!(p.length, 300.0);
        assert_eq!(p.window, (50.0, 250.0), "its window, either way round");
        assert_eq!(p.overlay.laps[1].channels["v"][0], 400.0);
        assert!(
            !p.overlay.laps[0].channels.contains_key("brake_pct"),
            "only what it draws"
        );
        assert_eq!(p.line.x, [0.0, 1.0, 2.0, 3.0]);
        assert_eq!(p.delta.len(), 2);
        assert_eq!(p.rows[0].laps.len(), 2, "corners against the first lap");
        // Pointing, zooming, moving, and back to the lap.
        p.interact(Interaction::Hover(Some(120.0)));
        assert_eq!(p.cursor, Some(120.0));
        p.interact(Interaction::Zoom {
            at: 150.0,
            factor: 0.5,
        });
        assert_eq!(p.window, (100.0, 200.0));
        p.interact(Interaction::Pan(150.0));
        assert_eq!(p.window, (200.0, 300.0), "held at the end");
        p.interact(Interaction::Zoom {
            at: 250.0,
            factor: 0.01,
        });
        assert_eq!(p.window, (249.5, 269.5), "no narrower than 20 m");
        p.interact(Interaction::Reset);
        assert_eq!(p.window, (0.0, 300.0));
        // The scatter's points: in the window, a series per lap.
        p.window = (100.0, 200.0);
        let pts = p.points("speed_kmh", "v");
        assert_eq!(pts.len(), 2);
        assert_eq!(pts[1].first(), Some(&(200.0, 400.0)));
        assert_eq!(pts[1].len(), 101);
        assert!(p.points("speed_kmh", "none").iter().all(Vec::is_empty));
        // A lap not loaded, or none at all.
        let missing = Key {
            session: "s".into(),
            lap: 7,
        };
        assert_eq!(
            panel(node, vec![missing], &data, &math, "s", None, None).err(),
            Some("L7 not loaded".into())
        );
        assert_eq!(
            panel(node, Vec::new(), &data, &math, "s", None, None).err(),
            Some("no laps".into())
        );
        let other = Key {
            session: "20261211-090000-race".into(),
            lap: 1,
        };
        let mut more = data.clone();
        more.insert(other.clone(), Arc::new(lap(1, 90.0)));
        let p = panel(
            node,
            vec![keys[0].clone(), other],
            &more,
            &math,
            "s",
            None,
            None,
        )
        .unwrap();
        assert_eq!(p.names, ["L1", "20261211 L1"]);
    }

    #[test]
    fn a_measure_is_worked_out_from_the_laps() {
        let b = board(json!([
            {"id": "root", "component": "Column", "children": ["t", "v", "g"]},
            {"id": "t", "component": "Measure", "label": "T", "laps": ["L1", "L2"], "stat": "time", "window": [100.0, 200.0]},
            {"id": "v", "component": "Measure", "label": "V", "laps": ["L1", "L2"], "stat": "min", "channel": "speed_kmh", "window": [100.0, 200.0]},
            {"id": "g", "component": "Measure", "label": "G", "laps": ["L1", "L2"], "stat": "max", "channel": "brake_pct", "window": [100.0, 200.0]}
        ]));
        let keys: Vec<Key> = [1, 2]
            .map(|lap| Key {
                session: "s".into(),
                lap,
            })
            .into();
        let mut slow = lap(2, 200.0);
        slow.time = vec![0.0, 6.0, 12.0, 18.0];
        let data = HashMap::from([
            (keys[0].clone(), Arc::new(lap(1, 100.0))),
            (keys[1].clone(), Arc::new(slow)),
        ]);
        let s = &b.surfaces[0];
        let at = |id: &str| {
            let node = &s.components[id];
            let p = panel(node, keys.clone(), &data, &[], "s", None, None).unwrap();
            measured(node, &p)
        };
        let line = |name: &str, value: &str, against: Option<(&str, Option<f64>)>| Measured {
            name: name.into(),
            value: value.into(),
            against: against.map(|(d, g)| (d.to_string(), g)),
        };
        assert_eq!(
            at("t"),
            [
                line("L1", "5.000 s", None),
                line("L2", "6.000 s", Some(("+1.000 s", Some(1.0))))
            ]
        );
        assert_eq!(
            at("v"),
            [
                line("L1", "100 km/h", None),
                line("L2", "200 km/h", Some(("+100 km/h", None)))
            ]
        );
        // Each lap brakes fully at 200 m: the same, so nothing beside it.
        assert_eq!(
            at("g"),
            [line("L1", "100.0 %", None), line("L2", "100.0 %", None)]
        );
        let graph = board(json!([{"id": "root", "component": "TrackMap", "laps": ["L1"]}]));
        let node = &graph.surfaces[0].components["root"];
        let p = panel(node, keys.clone(), &data, &[], "s", None, None).unwrap();
        assert!(measured(node, &p).is_empty());
        // No such channel, or a window over the line: nothing to show.
        let gone = [line("L1", "--", None), line("L2", "--", None)];
        for (channel, window) in [("rpm", [100.0, 200.0]), ("speed_kmh", [200.0, 100.0])] {
            let none = board(
                json!([{"id": "root", "component": "Measure", "label": "N", "laps": ["L1", "L2"], "stat": "min", "channel": channel, "window": window}]),
            );
            let node = &none.surfaces[0].components["root"];
            let p = panel(node, keys.clone(), &data, &[], "s", None, None).unwrap();
            assert_eq!(measured(node, &p), gone, "{channel} {window:?}");
        }
    }

    #[test]
    fn panels_read_what_they_draw_and_leave_out_the_gaps() {
        let keys: Vec<Key> = vec![Key {
            session: "s".into(),
            lap: 1,
        }];
        let mut gappy = lap(1, 100.0);
        gappy
            .channels
            .insert("brake_pct".into(), vec![0.0, f64::NAN, 100.0, 0.0]);
        gappy
            .channels
            .insert("gear".into(), vec![0.0, 2.0, 2.0, 0.0]);
        let data = HashMap::from([(keys[0].clone(), Arc::new(gappy))]);
        let at = |c: serde_json::Value| {
            let b = board(json!([c]));
            let node = b.surfaces[0].components["root"].clone();
            let p = panel(&node, keys.clone(), &data, &[], "s", None, None).unwrap();
            (node, p)
        };
        // A graph and a scatter read their channels; a point with a gap in
        // either is left out.
        let (_, p) = at(
            json!({"id": "root", "component": "LapGraph", "laps": ["L1"], "channels": ["brake_pct"]}),
        );
        assert!(p.overlay.laps[0].channels.contains_key("brake_pct"));
        let (_, p) = at(
            json!({"id": "root", "component": "Scatter", "laps": ["L1"], "x": "speed_kmh", "y": "brake_pct"}),
        );
        let points = p.points("speed_kmh", "brake_pct");
        assert!(!points[0].is_empty());
        assert!(
            points[0].len() < p.overlay.grid.len(),
            "the gap is left out"
        );
        assert!(
            points[0]
                .iter()
                .all(|(x, y)| x.is_finite() && y.is_finite())
        );
        // Time is in seconds whatever channel is named; an empty window
        // has nothing in it.
        let (node, p) = at(
            json!({"id": "root", "component": "Measure", "label": "T", "laps": ["L1"], "stat": "time", "channel": "speed_kmh", "window": [100.0, 200.0]}),
        );
        assert_eq!(measured(&node, &p)[0].value, "5.000 s");
        assert_eq!(p.window, (100.0, 200.0), "the measure's window");
        let (node, p) = at(
            json!({"id": "root", "component": "Measure", "label": "T", "laps": ["L1"], "stat": "time", "window": [100.0, 100.0]}),
        );
        assert_eq!(measured(&node, &p)[0].value, "--");
        // Bands a whole unit wide are whole numbers.
        let (node, p) = at(
            json!({"id": "root", "component": "Histogram", "laps": ["L1"], "channel": "gear", "bins": 2}),
        );
        assert_eq!(bands(&node, &p).unwrap().0, ["0〜1", "1〜2"]);
        // A measure alone opens at its window.
        let b = board(
            json!([{"id": "m", "component": "Measure", "label": "T", "laps": ["L3"], "stat": "time", "window": [10.0, 20.0]}]),
        );
        assert_eq!(
            focus_of(&b.surfaces[0]),
            Some((vec!["L3".to_string()], (10.0, 20.0)))
        );
    }

    #[test]
    fn a_histogram_shares_out_each_lap_by_band() {
        let keys: Vec<Key> = [1, 2]
            .map(|lap| Key {
                session: "s".into(),
                lap,
            })
            .into();
        let data = HashMap::from([
            (keys[0].clone(), Arc::new(lap(1, 100.0))),
            (keys[1].clone(), Arc::new(lap(2, 100.0))),
        ]);
        let at = |h: serde_json::Value| {
            let b = board(json!([h]));
            let node = &b.surfaces[0].components["root"];
            let p = panel(node, keys.clone(), &data, &[], "s", None, None).unwrap();
            bands(node, &p)
        };
        let h = |channel: &str, bins: serde_json::Value, window: serde_json::Value| json!({"id": "root", "component": "Histogram", "laps": ["L1", "L2"], "channel": channel, "bins": bins, "window": window});
        // Brake rises to 100 % at 200 m and back to 0 at 300 m, at a
        // steady speed: a pedal counts only while pressed (5 % or more),
        // and of that time a little under half is below 50 %.
        let (labels, shares) = at(h("brake_pct", json!(2), json!([300.0, 0.0]))).unwrap();
        assert_eq!(labels, ["0〜50", "50〜100"]);
        let per_mille: Vec<f64> = shares[1].iter().map(|s| (s * 1000.0).round()).collect();
        assert_eq!(per_mille, [472.0, 528.0]);
        assert!(pedal("throttle_pct") && pedal("clutch_pct") && !pedal("speed_kmh"));
        assert_eq!(
            at(h("brake_pct", json!(1), json!(null))).unwrap().0.len(),
            2
        );
        assert_eq!(
            at(h("brake_pct", json!(99), json!(null))).unwrap().0.len(),
            38,
            "40 at most: 2.5 wide from 5 %"
        );
        assert_eq!(
            at(h("brake_pct", json!(null), json!(null)))
                .unwrap()
                .0
                .len(),
            10
        );
        // A steady speed: one value, shown finely.
        let (labels, _) = at(h("speed_kmh", json!(2), json!(null))).unwrap();
        assert_eq!(labels[0], "100.00〜100.00");
        assert_eq!(at(h("rpm", json!(2), json!(null))), None);
        assert_eq!(
            at(json!({"id": "root", "component": "TrackMap", "laps": ["L1"]})),
            None
        );
    }

    #[test]
    fn a_setup_diff_shows_what_moved() {
        let row = |name: &str, before: Option<&str>| vr_lab::setup::SetupRow {
            group: "Chassis".into(),
            name: name.into(),
            value: "1".into(),
            before: before.map(str::to_string),
            delta: None,
        };
        let rows = vec![row("a", None), row("b", Some("0"))];
        let node = |all: bool| Node::SetupDiff { all };
        let names = |shown: Vec<vr_lab::setup::SetupRow>| -> Vec<String> {
            shown.into_iter().map(|r| r.name).collect()
        };
        assert_eq!(names(setup_shown(&node(false), rows.clone())), ["b"]);
        assert_eq!(names(setup_shown(&node(true), rows.clone())), ["a", "b"]);
        assert!(setup_shown(&Node::LapTimes {}, rows).is_empty());
    }
}
