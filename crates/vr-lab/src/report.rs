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

/// The figure of a lap over `range` of its length (lap fractions); none
/// where the lap has no sample of the channel there.
pub fn figure(lap: &LapData, channel: &str, stat: Stat, range: (f64, f64)) -> Option<f64> {
    let values = lap.channel(channel)?;
    let (from, to) = (range.0 * lap.length_m, range.1 * lap.length_m);
    let inside: Vec<(f64, f64)> = lap
        .distance
        .iter()
        .zip(values)
        .filter(|(d, v)| **d >= from && **d <= to && v.is_finite())
        .map(|(d, v)| (*d, *v))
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
}
