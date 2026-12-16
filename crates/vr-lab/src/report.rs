//! The channel report: a figure of one channel a lap, over the lap or one
//! corner of the run sheet. The columns an engineer adds to the sheet to
//! follow one thing over a run: the slowest speed in T1, the hottest
//! brake, the most steering in the last corner.

use anyhow::{Context, Result, bail};
use serde::Serialize;
use vr_server::SessionStore;

use crate::lap::{self, LapData, Want};
use crate::sheet::Sheet;
use crate::stats;

/// What is read of the channel's samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stat {
    Min,
    #[default]
    Mean,
    Max,
    /// Where the lowest is, metres from the line: the apex of a speed.
    MinAt,
    /// Where it first reaches [`stats::PEDAL_ON_PCT`], metres from the
    /// line: the brake or the throttle going on.
    OnAt,
}

impl Stat {
    pub const ALL: [Stat; 5] = [Stat::Min, Stat::Mean, Stat::Max, Stat::MinAt, Stat::OnAt];

    /// A place on the lap, in metres, not a value of the channel.
    pub fn is_place(self) -> bool {
        matches!(self, Stat::MinAt | Stat::OnAt)
    }

    pub fn label(self) -> &'static str {
        match self {
            Stat::Min => "最小",
            Stat::Mean => "平均",
            Stat::Max => "最大",
            Stat::MinAt => "最小地点",
            Stat::OnAt => "踏み始め地点",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Stat::Min => "min",
            Stat::Mean => "mean",
            Stat::Max => "max",
            Stat::MinAt => "min_at",
            Stat::OnAt => "on_at",
        }
    }
}

/// A column of the report: a channel, what is read of it, and where.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct Column {
    pub channel: String,
    pub stat: Stat,
    /// A corner of the run sheet ([`Sheet::corner_names`]); the whole lap
    /// for none.
    pub corner: Option<String>,
}

impl Column {
    /// `speed_kmh:min`, `brake_pct:max@T1`.
    pub fn parse(s: &str) -> Result<Self> {
        let (what, corner) = match s.split_once('@') {
            Some((w, c)) => (w, Some(c.trim().to_string())),
            None => (s, None),
        };
        let Some((channel, stat)) = what.split_once(':') else {
            bail!(
                "列は チャンネル:統計[@コーナー] で（統計は min・mean・max・min_at・on_at）: {s}"
            );
        };
        let stat = Stat::ALL
            .into_iter()
            .find(|k| k.key() == stat.trim())
            .with_context(|| format!("min・mean・max・min_at・on_at のどれか: {stat}"))?;
        let channel = channel.trim();
        if channel.is_empty() {
            bail!("チャンネルがありません: {s}");
        }
        Ok(Self {
            channel: channel.to_string(),
            stat,
            corner: corner.filter(|c| !c.is_empty()),
        })
    }

    /// `speed_kmh:min@T1`: as [`Column::parse`] reads it.
    pub fn spec(&self) -> String {
        match &self.corner {
            Some(c) => format!("{}:{}@{c}", self.channel, self.stat.key()),
            None => format!("{}:{}", self.channel, self.stat.key()),
        }
    }

    /// `T1 速度 最小`: the corner first, then the channel as a person reads it.
    pub fn label(&self) -> String {
        let name = crate::channels::info(&self.channel).label;
        match &self.corner {
            Some(c) => format!("{c} {name} {}", self.stat.label()),
            None => format!("{name} {}", self.stat.label()),
        }
    }
}

/// The file in the sessions folder that keeps the columns added in the
/// studio: one `channel:stat[@corner]` a line, `#` for a note. `vr lab
/// sheet` reads them too, as it reads the kept expressions.
pub const FILE: &str = "columns.txt";

/// The columns kept in `dir`; none when there is no file. A line that does
/// not read is told with its number.
pub fn load(dir: &std::path::Path) -> Result<Vec<Column>, String> {
    let text = match std::fs::read_to_string(dir.join(FILE)) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{FILE}: {e}")),
    };
    text.lines()
        .enumerate()
        .filter(|(_, l)| {
            let l = l.trim();
            !l.is_empty() && !l.starts_with('#')
        })
        .map(|(i, l)| Column::parse(l).map_err(|e| format!("{FILE}:{}: {e}", i + 1)))
        .collect()
}

/// Keeps `columns` in `dir`, in order.
pub fn save(dir: &std::path::Path, columns: &[Column]) -> std::io::Result<()> {
    let mut out = String::from("# ランシートに足す列。1 行に `チャンネル:統計[@コーナー]`。\n");
    for c in columns {
        out.push_str(&c.spec());
        out.push('\n');
    }
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join(FILE), out)
}

/// A column read off every lap of a sheet.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Values {
    pub column: Column,
    pub label: String,
    pub unit: &'static str,
    /// A lap of the sheet each, in its order: the lap and its figure.
    pub laps: Vec<(i32, Option<f64>)>,
}

/// The rows of a lap over `range` of its length (lap fractions, both
/// ends in) where `values` is known.
fn rows_in<'a>(
    lap: &'a LapData,
    values: &'a [f64],
    range: (f64, f64),
) -> impl Iterator<Item = usize> + 'a {
    let (from, to) = (range.0 * lap.length_m, range.1 * lap.length_m);
    (0..lap.distance.len()).filter(move |&i| {
        let d = lap.distance[i];
        d >= from && d <= to && values.get(i).is_some_and(|v| v.is_finite())
    })
}

/// The figure of a lap over `range` of its length (lap fractions); none
/// where the lap has no sample of the channel there.
pub fn figure(lap: &LapData, channel: &str, stat: Stat, range: (f64, f64)) -> Option<f64> {
    let values = lap.channel(channel)?;
    let inside: Vec<(f64, f64)> = rows_in(lap, values, range)
        .map(|i| (lap.distance[i], values[i]))
        .collect();
    let values: Vec<f64> = inside.iter().map(|(_, v)| *v).collect();
    match stat {
        Stat::Min => stats::stats(&values).map(|s| s.min),
        Stat::Mean => stats::stats(&values).map(|s| s.mean),
        Stat::Max => stats::stats(&values).map(|s| s.max),
        // The first of the lowest, where it is flat at the bottom.
        Stat::MinAt => inside
            .iter()
            .fold(None::<(f64, f64)>, |low, &(d, v)| match low {
                Some((_, l)) if l <= v => low,
                _ => Some((d, v)),
            })
            .map(|(d, _)| d),
        Stat::OnAt => inside
            .iter()
            .find(|(_, v)| *v >= stats::PEDAL_ON_PCT)
            .map(|(d, _)| *d),
    }
}

/// Where a corner of the sheet runs, as lap fractions: from its start to
/// the next one's, the last to the line. The whole lap for none; `None`
/// for a corner the sheet does not have.
pub fn range(sheet: &Sheet, corner: Option<&str>) -> Option<(f64, f64)> {
    let Some(c) = corner else {
        return Some((0.0, 1.0));
    };
    let k = sheet.corner_names.iter().position(|n| n == c)?;
    let from = *sheet.corner_starts.get(k)?;
    Some((from, sheet.corner_starts.get(k + 1).copied().unwrap_or(1.0)))
}

/// The column for every lap of the sheet of a kept session.
pub fn column(store: &SessionStore, sheet: &Sheet, column: &Column) -> Result<Values> {
    let at = range(sheet, column.corner.as_deref()).with_context(|| {
        format!(
            "コーナー {} はこのコースにありません",
            column.corner.as_deref().unwrap_or_default()
        )
    })?;
    let want = Want::only(&[column.channel.as_str()]);
    let laps = sheet
        .rows
        .iter()
        .map(|r| {
            let figure = lap::load(store, &sheet.session, r.lap, &want)
                .ok()
                .and_then(|d| figure(&d, &column.channel, column.stat, at));
            (r.lap, figure)
        })
        .collect();
    Ok(Values {
        label: column.label(),
        unit: if column.stat.is_place() {
            "m"
        } else {
            crate::channels::unit(&column.channel)
        },
        column: column.clone(),
        laps,
    })
}

/// Where the throttle goes back on in `range` (lap fractions), in metres
/// from the line, as the exit reads it ([`crate::exit`]): after the brake
/// comes off (the slowest point without a brake channel), the first point
/// [`stats::PEDAL_ON_PCT`] over the least throttle from there, kept over
/// half of that for [`crate::exit::PICKUP_HOLD_S`]. A steady touch held
/// through the turn is not the pick-up. `None` without the channels or a
/// pick-up there.
pub fn pickup(lap: &LapData, range: (f64, f64)) -> Option<f64> {
    let throttle = lap.channel("throttle_pct")?;
    let rows: Vec<usize> = rows_in(lap, throttle, range).collect();
    let released = match lap.channel("brake_pct") {
        Some(b) => rows
            .iter()
            .rposition(|&i| b.get(i).is_some_and(|b| *b >= stats::PEDAL_ON_PCT))
            .map_or(0, |k| k + 1),
        None => {
            let slowest = figure(lap, "speed_kmh", Stat::MinAt, range)?;
            rows.iter().position(|&i| lap.distance[i] >= slowest)?
        }
    };
    let rows = rows.get(released..)?;
    let low = rows
        .iter()
        .map(|&i| throttle[i])
        .fold(f64::INFINITY, f64::min);
    let on = stats::PEDAL_ON_PCT;
    rows.iter()
        .enumerate()
        .find(|&(k, &i)| {
            throttle[i] >= low + on
                && rows[k..]
                    .iter()
                    .take_while(|&&j| lap.time[j] - lap.time[i] < crate::exit::PICKUP_HOLD_S)
                    .all(|&j| throttle[j] > low + on / 2.0)
        })
        .map(|(_, &i)| lap.distance[i])
}

/// A figure over the laps: its mean, its spread (σ, the sample's) and its
/// value on the lap fastest through the corner.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Spread {
    pub mean: f64,
    pub sd: f64,
    /// The lowest and highest lap: with few laps a range says more than σ.
    pub min: f64,
    pub max: f64,
    /// On the lap with the corner's best time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub best: Option<f64>,
}

/// The spread of `values` (a figure a lap, the fastest lap's at `best`):
/// `None` under two values.
pub fn spread(values: &[Option<f64>], best: Option<usize>) -> Option<Spread> {
    let v: Vec<f64> = values.iter().flatten().copied().collect();
    if v.len() < 2 {
        return None;
    }
    let n = v.len() as f64;
    let mean = v.iter().sum::<f64>() / n;
    let sd = (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0)).sqrt();
    Some(Spread {
        mean,
        sd,
        min: v.iter().copied().fold(f64::INFINITY, f64::min),
        max: v.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        best: best.and_then(|k| values.get(k).copied().flatten()),
    })
}

/// A corner of the run sheet over every lap that counts for pace: where
/// the brake goes on, the slowest speed, where the throttle goes back on
/// and the corner's time. How alike the laps are, beside the two laps the
/// corner tab draws.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CornerSpread {
    pub corner: String,
    /// Laps read.
    pub laps: usize,
    /// The lap fastest through the corner.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub best_lap: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brake_on_m: Option<Spread>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_kmh: Option<Spread>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pickup_m: Option<Spread>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_s: Option<Spread>,
}

/// The channels a corner's spread reads.
pub const SPREAD_CHANNELS: [&str; 3] = ["brake_pct", "speed_kmh", "throttle_pct"];

/// The figures of a corner off one lap: brake on, slowest speed, pick-up.
pub fn corner_figures(lap: &LapData, range: (f64, f64)) -> [Option<f64>; 3] {
    [
        figure(lap, "brake_pct", Stat::OnAt, range),
        figure(lap, "speed_kmh", Stat::Min, range),
        pickup(lap, range),
    ]
}

/// A lap of a corner: its number, its figures ([`corner_figures`]) and
/// its time through the corner.
pub type CornerLap = (i32, [Option<f64>; 3], Option<f64>);

/// [`CornerSpread`] off `laps`, a lap's figures ([`corner_figures`]) and
/// its time through the corner each.
pub fn corner_spread_of(corner: &str, laps: &[CornerLap]) -> CornerSpread {
    let best = laps
        .iter()
        .enumerate()
        .filter_map(|(k, l)| Some((k, l.2?)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(k, _)| k);
    let column = |j: usize| -> Vec<Option<f64>> { laps.iter().map(|l| l.1[j]).collect() };
    let times: Vec<Option<f64>> = laps.iter().map(|l| l.2).collect();
    CornerSpread {
        corner: corner.to_string(),
        laps: laps.len(),
        best_lap: best.map(|k| laps[k].0),
        brake_on_m: spread(&column(0), best),
        min_kmh: spread(&column(1), best),
        pickup_m: spread(&column(2), best),
        time_s: spread(&times, best),
    }
}

/// A corner of the sheet over its laps that count for pace.
pub fn corner_spread(store: &SessionStore, sheet: &Sheet, corner: &str) -> Result<CornerSpread> {
    range(sheet, Some(corner))
        .with_context(|| format!("コーナー {corner} はこのコースにありません"))?;
    spreads(store, sheet, &[corner])
        .pop()
        .with_context(|| format!("コーナー {corner} を読めません"))
}

/// Each of `corners` (names of the sheet's) over the laps that count for
/// pace, every lap loaded once; a name the sheet does not have is left
/// out.
pub fn spreads(store: &SessionStore, sheet: &Sheet, corners: &[&str]) -> Vec<CornerSpread> {
    let at: Vec<(usize, &str, (f64, f64))> = corners
        .iter()
        .filter_map(|c| {
            let k = sheet.corner_names.iter().position(|n| n == c)?;
            Some((k, *c, range(sheet, Some(c))?))
        })
        .collect();
    let want = Want::only(&SPREAD_CHANNELS);
    let counted: Vec<&crate::sheet::SheetRow> = sheet.rows.iter().filter(|r| r.clean).collect();
    let numbers: Vec<i32> = counted.iter().map(|r| r.lap).collect();
    let laps: Vec<(&crate::sheet::SheetRow, Option<LapData>)> = counted
        .into_iter()
        .zip(lap::load_many(store, &sheet.session, &numbers, &want))
        .collect();
    at.iter()
        .map(|(k, c, range)| {
            let read: Vec<_> = laps
                .iter()
                .map(|(r, d)| {
                    let figures = d.as_ref().map_or([None; 3], |d| corner_figures(d, *range));
                    (r.lap, figures, r.corners.get(*k).copied().flatten())
                })
                .collect();
            corner_spread_of(c, &read)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::lap::Source;

    fn lap() -> LapData {
        LapData {
            session: "s".into(),
            lap: 2,
            time_s: Some(40.0),
            length_m: 400.0,
            source: Source::Lake,
            distance: vec![0.0, 100.0, 200.0, 300.0, 400.0],
            time: vec![0.0, 10.0, 20.0, 30.0, 40.0],
            channels: BTreeMap::from([(
                "speed_kmh".to_string(),
                vec![100.0, 80.0, f64::NAN, 140.0, 160.0],
            )]),
            x: Vec::new(),
            y: Vec::new(),
        }
    }

    #[test]
    fn a_column_is_written_channel_stat_and_corner() {
        assert_eq!(
            Column::parse("speed_kmh:min@T1").unwrap(),
            Column {
                channel: "speed_kmh".into(),
                stat: Stat::Min,
                corner: Some("T1".into())
            }
        );
        let lap = Column::parse(" brake_pct : max ").unwrap();
        assert_eq!(
            (lap.channel.as_str(), lap.stat, lap.corner),
            ("brake_pct", Stat::Max, None)
        );
        assert_eq!(Column::parse("speed_kmh:mean@").unwrap().corner, None);
        for bad in ["speed_kmh", "speed_kmh:avg", ":min", "@T1"] {
            assert!(Column::parse(bad).is_err(), "{bad}");
        }
        assert_eq!(
            Column::parse("speed_kmh:min@T1").unwrap().label(),
            "T1 速度 最小"
        );
        assert_eq!(Column::parse("speed_kmh:max").unwrap().label(), "速度 最大");
        assert_eq!(
            Stat::ALL.map(Stat::label),
            ["最小", "平均", "最大", "最小地点", "踏み始め地点"]
        );
        assert_eq!(
            Stat::ALL.map(Stat::is_place),
            [false, false, false, true, true]
        );
        assert_eq!(
            Column::parse("speed_kmh:min_at@T1").unwrap().stat,
            Stat::MinAt
        );
        assert_eq!(Column::parse("brake_pct:on_at").unwrap().stat, Stat::OnAt);
        assert_eq!(Stat::default(), Stat::Mean);
    }

    #[test]
    fn a_figure_reads_the_samples_inside_the_range() {
        let l = lap();
        // The whole lap, the unknown sample left out.
        assert_eq!(figure(&l, "speed_kmh", Stat::Min, (0.0, 1.0)), Some(80.0));
        assert_eq!(figure(&l, "speed_kmh", Stat::Max, (0.0, 1.0)), Some(160.0));
        assert_eq!(figure(&l, "speed_kmh", Stat::Mean, (0.0, 1.0)), Some(120.0));
        // 100 to 300 m, both ends in.
        assert_eq!(
            figure(&l, "speed_kmh", Stat::Max, (0.25, 0.75)),
            Some(140.0)
        );
        assert_eq!(figure(&l, "speed_kmh", Stat::Min, (0.25, 0.75)), Some(80.0));
        // Only the unknown sample: none.
        assert_eq!(figure(&l, "speed_kmh", Stat::Min, (0.5, 0.5)), None);
        assert_eq!(figure(&l, "rpm", Stat::Min, (0.0, 1.0)), None);
        // Where: the lowest at 100 m; from 150 m on, the lowest left is at
        // 300 m (the unknown at 200 m is no value).
        assert_eq!(
            figure(&l, "speed_kmh", Stat::MinAt, (0.0, 1.0)),
            Some(100.0)
        );
        assert_eq!(
            figure(&l, "speed_kmh", Stat::MinAt, (0.375, 1.0)),
            Some(300.0)
        );
        assert_eq!(figure(&l, "speed_kmh", Stat::MinAt, (0.5, 0.5)), None);
        let mut flat = lap();
        flat.channels
            .insert("speed_kmh".into(), vec![90.0, 80.0, 80.0, 85.0, 80.0]);
        assert_eq!(
            figure(&flat, "speed_kmh", Stat::MinAt, (0.0, 1.0)),
            Some(100.0),
            "the first"
        );
        // On: the brake from 5 % on, 4.9 is not yet.
        let mut brake = lap();
        brake
            .channels
            .insert("brake_pct".into(), vec![0.0, 4.9, 5.0, 80.0, 0.0]);
        assert_eq!(
            figure(&brake, "brake_pct", Stat::OnAt, (0.0, 1.0)),
            Some(200.0)
        );
        assert_eq!(
            figure(&brake, "brake_pct", Stat::OnAt, (0.75, 1.0)),
            Some(300.0)
        );
        assert_eq!(figure(&brake, "brake_pct", Stat::OnAt, (1.0, 1.0)), None);
    }

    #[test]
    fn a_corner_runs_to_the_next_ones_start() {
        let mut s = crate::sheet::of("s", Vec::new());
        assert_eq!(range(&s, None), Some((0.0, 1.0)));
        assert_eq!(range(&s, Some("T1")), None);
        s.corner_names = vec!["T1".into(), "T2".into()];
        s.corner_starts = vec![0.0, 0.25];
        assert_eq!(range(&s, Some("T1")), Some((0.0, 0.25)));
        assert_eq!(range(&s, Some("T2")), Some((0.25, 1.0)));
        assert_eq!(range(&s, Some("T3")), None);
    }

    #[test]
    fn columns_are_kept_a_line_each() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path()), Ok(Vec::new()), "nothing kept yet");
        let kept = vec![
            Column::parse("speed_kmh:min_at@T1").unwrap(),
            Column::parse("brake_pct:on_at").unwrap(),
        ];
        assert_eq!(kept[0].spec(), "speed_kmh:min_at@T1");
        assert_eq!(kept[1].spec(), "brake_pct:on_at");
        let sub = dir.path().join("sessions");
        save(&sub, &kept).unwrap();
        assert_eq!(load(&sub), Ok(kept));
        std::fs::write(sub.join(FILE), "# note\n\nspeed_kmh:max\nbad\n").unwrap();
        assert!(load(&sub).unwrap_err().starts_with("columns.txt:4: "));
        std::fs::remove_file(sub.join(FILE)).unwrap();
        std::fs::create_dir(sub.join(FILE)).unwrap();
        assert!(load(&sub).unwrap_err().starts_with("columns.txt: "));
    }

    #[test]
    fn the_throttle_comes_back_on_as_the_exit_reads_it() {
        // A row every 50 m, 0.1 s apart, 300 m at 0 s: the hold takes two
        // rows, the third exactly the hold after.
        let mut l = lap();
        l.distance = (0..9).map(|k| f64::from(k) * 50.0).collect();
        l.time = (0..9).map(|k| f64::from(k - 6) * 0.1).collect();
        l.channels.insert(
            "speed_kmh".into(),
            vec![200.0, 150.0, 100.0, 80.0, 82.0, 90.0, 110.0, 130.0, 150.0],
        );
        l.channels.insert(
            "brake_pct".into(),
            vec![0.0, 90.0, 60.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        );
        // Full at the line, a steady 8 % touch through the turn, a blip to
        // 14 % that drops back to 10 %, then on at 300 m.
        let set = |l: &mut LapData, k: usize, v: f64| {
            l.channels.get_mut("throttle_pct").unwrap()[k] = v;
        };
        l.channels.insert(
            "throttle_pct".into(),
            vec![100.0, 0.0, 0.0, 8.0, 14.0, 10.0, 13.0, 60.0, 100.0],
        );
        // From the brake's release (150 m): the least is 8 %, on at
        // exactly 13 % and kept; the blip at 200 m falls back to 10 %, not
        // over 10.5.
        assert_eq!(pickup(&l, (0.0, 1.0)), Some(300.0));
        // Dropping back to exactly half over the least is not kept.
        set(&mut l, 5, 10.5);
        assert_eq!(pickup(&l, (0.0, 1.0)), Some(300.0));
        // Kept over half but never the full 5 % over: not on yet.
        set(&mut l, 4, 10.0);
        set(&mut l, 5, 12.0);
        assert_eq!(pickup(&l, (0.0, 1.0)), Some(300.0));
        set(&mut l, 4, 14.0);
        set(&mut l, 5, 10.0);
        // The hold is counted from the row, whatever the clock says there.
        let time = l.time.clone();
        for t in &mut l.time {
            *t += 1.0;
        }
        assert_eq!(pickup(&l, (0.0, 1.0)), Some(300.0));
        l.time = time;
        // Dropping back exactly the hold after: held long enough.
        set(&mut l, 8, 9.0);
        assert_eq!(pickup(&l, (0.0, 1.0)), Some(300.0));
        set(&mut l, 8, 100.0);
        // The brake on at exactly 5 % at 300 m: from after it.
        l.channels.get_mut("brake_pct").unwrap()[6] = 5.0;
        assert_eq!(pickup(&l, (0.0, 1.0)), Some(400.0));
        l.channels.get_mut("brake_pct").unwrap()[6] = 0.0;
        // Braking to the end of the range: nothing after it.
        assert_eq!(pickup(&l, (0.0, 0.1)), None);
        // No brake: from the slowest point (150 m), its own throttle in.
        let brake = l.channels.remove("brake_pct").unwrap();
        assert_eq!(pickup(&l, (0.0, 1.0)), Some(300.0));
        set(&mut l, 3, 2.0);
        assert_eq!(pickup(&l, (0.0, 1.0)), Some(200.0));
        l.channels.insert("brake_pct".into(), brake);
        l.channels.remove("throttle_pct");
        assert_eq!(pickup(&l, (0.0, 1.0)), None);
    }

    #[test]
    fn a_spread_is_the_mean_the_sample_sigma_and_the_best_laps_value() {
        let s = spread(&[Some(1.0), None, Some(3.0)], Some(2)).unwrap();
        assert_eq!((s.mean, s.best), (2.0, Some(3.0)));
        assert!((s.sd - 2.0_f64.sqrt()).abs() < 1e-12);
        let r = spread(&[Some(2.0), Some(-1.0), None, Some(5.0)], None).unwrap();
        assert_eq!((r.min, r.max), (-1.0, 5.0));
        // The sample σ: over n − 1, 1 for 1, 2, 3.
        assert_eq!(
            spread(&[Some(1.0), Some(2.0), Some(3.0)], None).unwrap().sd,
            1.0
        );
        assert_eq!(spread(&[Some(1.0), Some(3.0)], Some(5)).unwrap().best, None);
        assert_eq!(spread(&[Some(1.0), None], None), None);
    }

    #[test]
    fn a_corner_over_its_laps_names_the_fastest_through_it() {
        let laps = [
            (2, [Some(100.0), Some(80.0), Some(200.0)], Some(10.2)),
            (3, [Some(104.0), Some(84.0), Some(190.0)], Some(10.0)),
            (4, [None, Some(82.0), None], None),
        ];
        let c = corner_spread_of("T1", &laps);
        assert_eq!((c.laps, c.best_lap), (3, Some(3)));
        assert_eq!(c.brake_on_m.unwrap().mean, 102.0);
        assert_eq!(c.brake_on_m.unwrap().best, Some(104.0));
        assert_eq!(c.min_kmh.unwrap().mean, 82.0);
        assert_eq!(c.pickup_m.unwrap().best, Some(190.0));
        assert_eq!(c.time_s.unwrap().best, Some(10.0));
        assert_eq!(corner_spread_of("T1", &[]).best_lap, None);
    }
}
