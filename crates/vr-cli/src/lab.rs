//! `vr lab`: analysis of kept sessions, the same numbers the studio shows.

use std::process::ExitCode;

use anyhow::{Context, bail};
use clap::Subcommand;
use vr_engine::render::fmt_lap;
use vr_lab::{compare, lap, library, stats};
use vr_server::{FindError, SessionStore, sessions_dir};

use crate::{EXIT_NOT_FOUND, Format};

mod text;
use text::*;

#[derive(Debug, Clone, Subcommand)]
pub enum LabCmd {
    /// The kept sessions with their tags, laps and size on disk.
    Library {
        /// Only sessions whose track contains this.
        #[arg(long)]
        track: Option<String>,
        /// Only sessions whose car contains this.
        #[arg(long)]
        car: Option<String>,
        /// Only sessions with this tag (repeat for several).
        #[arg(long)]
        tag: Vec<String>,
        /// Only sessions whose id, track, car, note or a tag contains this.
        #[arg(long)]
        text: Option<String>,
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    /// The channels of the player's car that can be drawn and compared.
    Channels {
        /// Only channels whose key or name contains this.
        filter: Option<String>,
    },
    /// The laps of a session there is data for, and where from.
    Laps {
        /// Id, the beginning of one, `last`, or a number (1 is the newest).
        session: String,
    },
    /// The spread of channels over one lap, and how the pedals were used.
    Stats {
        /// `SESSION:LAP`, e.g. `last:5`.
        lap: String,
        /// Channels (default: speed, pedals, steering, lateral and
        /// longitudinal G, and the --math channels).
        #[arg(long = "channel")]
        channels: Vec<String>,
        /// A channel worked out from others: `NAME=EXPRESSION`, e.g.
        /// `pedals=throttle_pct-brake_pct` (repeat for several).
        #[arg(long)]
        math: Vec<String>,
    },
    /// How often a channel sat in each band over one lap (damper speeds,
    /// tyre temperatures, steering).
    Histogram {
        /// `SESSION:LAP`.
        lap: String,
        #[arg(long)]
        channel: String,
        #[arg(long, default_value_t = 20)]
        bins: usize,
        /// The bands from here (default: the smallest value).
        #[arg(long, allow_negative_numbers = true)]
        from: Option<f64>,
        /// The bands up to here (default: the largest value).
        #[arg(long, allow_negative_numbers = true)]
        to: Option<f64>,
        /// A channel worked out from others: `NAME=EXPRESSION`.
        #[arg(long)]
        math: Vec<String>,
    },
    /// Every lap of a session on one line: lap and sector times (the game's
    /// sectors, or thirds of the lap where it tells none), the gap to the best, top and slowest speed, full throttle
    /// and braking, fuel and tyre temperatures.
    Sheet {
        /// Id, the beginning of one, `last`, or a number (1 is the newest).
        session: String,
        /// A column more, a figure of a channel a lap: `speed_kmh:min@T1`
        /// (min, mean, max, min_at for where the lowest is, on_at for where
        /// a pedal goes on, both metres from the line; over a corner of the
        /// sheet, or the whole lap without `@`). Repeatable.
        #[arg(long = "column", value_name = "CHANNEL:STAT[@CORNER]")]
        columns: Vec<String>,
    },
    /// The pace of a run: each clean lap put back to the last one's fuel,
    /// how fast the tyres fade once the fuel is out, and how far the laps
    /// and each sector stray from that line.
    Pace {
        /// Id, the beginning of one, `last`, or a number (1 is the newest).
        session: String,
    },
    /// Laps side by side, corner by corner: the time each gained or lost
    /// against the first, its slowest speed, and the best of each corner
    /// put together.
    Compare {
        /// `SESSION:LAP` each; the first is the reference. Laps of
        /// different sessions can be compared.
        #[arg(required = true, num_args = 2..)]
        laps: Vec<String>,
    },
    /// How each lap brakes for each corner against the first: the shape of
    /// the pedal (to the peak, held, let off, turning), the time lost in
    /// each part and why, wheels locking, and what half a point of brake
    /// bias would do by a simple model (with its assumptions and how sure
    /// it is).
    Brake {
        /// `SESSION:LAP` each; the first is the reference.
        #[arg(required = true)]
        laps: Vec<String>,
    },
    /// How each lap leaves each corner against the first: where the
    /// throttle goes back on, how long to full, lifts, rear wheels
    /// spinning, the exit speed, and the time lost in each part and why.
    Exits {
        /// `SESSION:LAP` each; the first is the reference.
        #[arg(required = true)]
        laps: Vec<String>,
    },
    /// How the car turns for its steering: understeer by part of the
    /// corner and speed band for each lap, each corner against the first,
    /// and what the lean of the balance asks of the setup.
    Balance {
        /// `SESSION:LAP` each; the first is the reference.
        #[arg(required = true)]
        laps: Vec<String>,
    },
    /// The platform over the laps: ride heights front and rear by speed
    /// band, the floor on the road, the dampers' speeds, and the changes.
    Platform {
        /// `SESSION:LAP` each.
        #[arg(required = true)]
        laps: Vec<String>,
    },
    /// The changes up of the second lap (else the first) against the
    /// first: revs and speed in each gear, where the next gear begins to
    /// pull harder (read off all the laps given), the limiter and changes
    /// down past it.
    Shifts {
        /// `SESSION:LAP` each; the first is the reference.
        #[arg(required = true)]
        laps: Vec<String>,
    },
    /// Each tyre of each lap: temperature across the tread, pressure and
    /// wear, and the pressure, camber and balance changes they ask for.
    Tyres {
        /// `SESSION:LAP` each.
        #[arg(required = true)]
        laps: Vec<String>,
    },
    /// The line through each corner against the first lap: where each
    /// turns in, its apex and tightest radius, and how far inside or
    /// outside the first lap's line it runs.
    Lines {
        /// `SESSION:LAP` each; the first is the reference.
        #[arg(required = true)]
        laps: Vec<String>,
    },
    /// Channels of laps at the same distances, for a graph: every `--step`
    /// metres, with the time behind the first lap.
    Trace {
        /// `SESSION:LAP` each; the first is the reference.
        #[arg(required = true)]
        laps: Vec<String>,
        #[arg(long = "channel")]
        channels: Vec<String>,
        /// Metres between two points.
        #[arg(long, default_value_t = 10.0)]
        step: f64,
        /// A channel worked out from others: `NAME=EXPRESSION`.
        #[arg(long)]
        math: Vec<String>,
    },
    /// Runs side by side, a line a figure: counted laps, best, mean of the
    /// best three, tyre fade, spread, each corner's mean time and the
    /// tyres. With one run, the runs of the same car on the same track.
    Outings {
        /// Id, the beginning of one, `last`, or a number (1 is the newest),
        /// each.
        #[arg(required = true)]
        sessions: Vec<String>,
    },
    /// Laps as CSV, a row every `--step` metres: each lap's time, its time
    /// behind the first and its channels (every one recorded, or those
    /// named), for a spreadsheet or another analysis tool.
    Export {
        /// `SESSION:LAP` each; the first is the reference.
        #[arg(required = true)]
        laps: Vec<String>,
        #[arg(long = "channel")]
        channels: Vec<String>,
        /// Metres between two rows.
        #[arg(long, default_value_t = 1.0)]
        step: f64,
        /// The file to write; standard output without it.
        #[arg(long)]
        out: Option<std::path::PathBuf>,
    },
    /// A session as a MoTeC log for i2: every kept lap one after another
    /// at `--hz`, in `.ld`, with the lap beacons in `.ldx` beside it.
    Motec {
        /// Id, the beginning of one, `last`, or a number (1 is the newest).
        session: String,
        /// Samples a second.
        #[arg(long, default_value_t = vr_lab::ld::HZ)]
        hz: u16,
        /// The `.ld` file to write; `<session>.ld` here without it.
        #[arg(long)]
        out: Option<std::path::PathBuf>,
    },
    /// The AI dashboard's answers: the catalog of panels, and a check of an
    /// answer before it is given.
    Board {
        #[command(subcommand)]
        cmd: BoardCmd,
    },
    /// The kept channel expressions (`math.txt` in the sessions folder),
    /// which every command and the studio can draw by name.
    Math {
        /// Keeps `NAME=EXPRESSION`, in place of one of the same name.
        #[arg(long)]
        add: Vec<String>,
        /// Forgets the expression of this name.
        #[arg(long)]
        remove: Vec<String>,
    },
    /// What the driver said about a session, at a place on a lap: kept a
    /// note a line, the same notes the studio marks on its graphs.
    Notes {
        /// Id, the beginning of one, `last`, or a number (1 is the newest).
        session: String,
        /// Keeps a note: `LAP METRES TAG TEXT`, the tag one of under,
        /// over, traction, brake, other (`3 1234 under 入口で逃げる`).
        #[arg(long)]
        add: Vec<String>,
        /// Forgets the note of this number (1 is the first listed).
        #[arg(long)]
        remove: Vec<usize>,
    },
    /// The player's laps in a race against another car's, lap by lap,
    /// and the pace between them on the laps both count.
    Rival {
        /// Id, the beginning of one, `last`, or a number (1 is the newest).
        session: String,
        /// The other car's number, as the result lists it.
        number: String,
    },
    /// How alike the laps that count for pace take a corner: where the
    /// brake goes on, the slowest speed, where the throttle goes back on
    /// and the corner's time, each as mean ± σ and on the lap fastest
    /// through it. Every corner of the run sheet, or one.
    Spread {
        /// Id, the beginning of one, `last`, or a number (1 is the newest).
        session: String,
        /// One corner of the sheet: `T1`.
        #[arg(long)]
        corner: Option<String>,
    },
    /// The corners of a session's track: where each runs on the lap. On a
    /// track with none written in the program they are read off the best
    /// lap and kept in `tracks/` of the sessions folder, where they can be
    /// named, joined, or read again.
    Corners {
        /// Id, the beginning of one, `last`, or a number (1 is the newest).
        session: String,
        /// Gives a corner a name: `T3=Eau Rouge`.
        #[arg(long)]
        name: Vec<String>,
        /// Joins two corners one after the other: `T3+T4` (named `T3-4`).
        #[arg(long)]
        join: Vec<String>,
        /// Not a corner (a lift on a straight): `T7`.
        #[arg(long)]
        drop: Vec<String>,
        /// Reads the corners off this session's best lap again (or `--lap`),
        /// in place of those kept (names given are lost).
        #[arg(long)]
        again: bool,
        /// The lap `--again` reads the corners off.
        #[arg(long, requires = "again")]
        lap: Option<i32>,
    },
    /// What to try next run, kept with a session a line each; and how
    /// what was set after the run before it went (its corner's mean time
    /// then and now, against the corner's spread).
    Targets {
        /// Id, the beginning of one, `last`, or a number (1 is the newest).
        session: String,
        /// Keeps a target: `T2 のブレーキを 2 m 奥へ` (the corner named
        /// is what is read next run).
        #[arg(long)]
        add: Vec<String>,
        /// Forgets the target of this number (1 is the first listed).
        #[arg(long)]
        remove: Vec<usize>,
    },
}

#[derive(Debug, Clone, Subcommand)]
pub enum BoardCmd {
    /// The components an answer may use (A2UI catalog `vr:telemetry/1`).
    Catalog,
    /// Reads an answer (A2UI JSON lines, or text with ```a2ui fences) from
    /// the file, or stdin, and says what the board would show or what is
    /// wrong.
    Check {
        file: Option<std::path::PathBuf>,
        /// Also checks that the laps it names are there: `L5` and `best`
        /// in this session (id, its beginning, `last` or a number), and
        /// `SESSION:LAP` in theirs.
        #[arg(long)]
        session: Option<String>,
    },
}

pub fn run(cmd: LabCmd, fmt: Format) -> anyhow::Result<ExitCode> {
    let store = SessionStore::new(sessions_dir());
    match dispatch(&store, cmd, fmt) {
        Err(e) if e.downcast_ref::<FindError>().is_some() => {
            eprintln!("error: {e}");
            Ok(ExitCode::from(EXIT_NOT_FOUND))
        }
        other => other.map(|()| ExitCode::SUCCESS),
    }
}

/// `last:5` → (`last`, 5).
fn spec(s: &str) -> anyhow::Result<(String, i32)> {
    let (session, lap) = s
        .rsplit_once(':')
        .with_context(|| format!("{s}: expected SESSION:LAP, e.g. last:5"))?;
    let lap = lap
        .parse()
        .with_context(|| format!("{s}: the lap is not a number"))?;
    Ok((session.to_string(), lap))
}

fn load(store: &SessionStore, s: &str, want: &lap::Want) -> anyhow::Result<lap::LapData> {
    let (session, n) = spec(s)?;
    lap::load(store, &session, n, want)
}

/// A lap with `keys`, some of which `defs` may define.
fn load_math(
    store: &SessionStore,
    s: &str,
    keys: &[&str],
    defs: &[vr_lab::math::Definition],
) -> anyhow::Result<lap::LapData> {
    let defs = vr_lab::math::reached(keys, defs);
    let need = vr_lab::math::needs(keys, &defs);
    let need: Vec<&str> = need.iter().map(String::as_str).collect();
    let mut l = load(store, s, &lap::Want::only(&need))?;
    vr_lab::math::apply(&mut l, &defs).map_err(anyhow::Error::msg)?;
    Ok(l)
}

/// The kept expressions and the `--math` ones, which win, and the given
/// ones alone (they are drawn by default; the kept ones when named).
fn math(
    store: &SessionStore,
    texts: &[String],
) -> anyhow::Result<(Vec<vr_lab::math::Definition>, Vec<vr_lab::math::Definition>)> {
    let given = vr_lab::math::definitions(texts).map_err(anyhow::Error::msg)?;
    let kept = vr_lab::math::load(store.dir()).map_err(anyhow::Error::msg)?;
    Ok((vr_lab::math::merge(kept, &given), given))
}

const STATS: [&str; 6] = [
    "speed_kmh",
    "throttle_pct",
    "brake_pct",
    "steer_deg",
    "lat_g",
    "long_g",
];

fn num(v: f64, places: usize) -> String {
    if v.is_finite() {
        format!("{v:.places$}")
    } else {
        "--".into()
    }
}

fn dispatch(store: &SessionStore, cmd: LabCmd, fmt: Format) -> anyhow::Result<()> {
    match cmd {
        LabCmd::Library {
            track,
            car,
            tag,
            text,
            limit,
        } => {
            let filter = library::Filter {
                track,
                car,
                tags: tag,
                text,
            };
            let all = library::list(store, &filter);
            let rows: Vec<&library::Entry> = all.iter().take(limit).collect();
            match fmt {
                Format::Json => crate::out::json(&rows)?,
                Format::Text if rows.is_empty() => println!("no sessions"),
                Format::Text => {
                    let total: u64 = all.iter().map(|e| e.bytes).sum();
                    for (i, e) in rows.iter().enumerate() {
                        let mut line = format!(
                            "{}. {} | {} | {} | laps {} | best {} | {}{}",
                            i + 1,
                            e.id,
                            e.track.as_deref().unwrap_or("--"),
                            e.car.as_deref().unwrap_or("--"),
                            e.laps,
                            e.best_lap_s.map_or("--".into(), fmt_lap),
                            vr_server::lake::size_text(e.bytes),
                            if e.has_lake { "" } else { " (laps only)" },
                        );
                        if !e.tags.is_empty() {
                            line.push_str(&format!(" | tags: {}", e.tags.join(", ")));
                        }
                        if let Some(n) = &e.note {
                            line.push_str(&format!(" | note: {n}"));
                        }
                        println!("{line}");
                    }
                    println!(
                        "{} sessions, {}",
                        all.len(),
                        vr_server::lake::size_text(total)
                    );
                }
            }
        }
        LabCmd::Channels { filter } => {
            let f = filter.map(|f| f.to_lowercase());
            let rows: Vec<vr_lab::ChannelInfo> = vr_lab::channels::all()
                .into_iter()
                .filter(|c| {
                    f.as_ref().is_none_or(|f| {
                        c.key.to_lowercase().contains(f) || c.label.to_lowercase().contains(f)
                    })
                })
                .collect();
            match fmt {
                Format::Json => crate::out::json(&rows)?,
                Format::Text => {
                    for g in vr_lab::Group::ALL {
                        let of: Vec<String> = rows
                            .iter()
                            .filter(|c| c.group == g)
                            .map(|c| match c.unit {
                                "" => format!("{} ({})", c.key, c.label),
                                u => format!("{} ({}, {u})", c.key, c.label),
                            })
                            .collect();
                        if !of.is_empty() {
                            println!("{}: {}", g.label(), of.join("; "));
                        }
                    }
                }
            }
        }
        LabCmd::Laps { session } => {
            let r = store.find(&session)?;
            let laps = lap::kept(store, &r.id)?;
            #[derive(serde::Serialize)]
            struct Line {
                lap: i32,
                time_s: Option<f64>,
                pit: bool,
                source: lap::Source,
            }
            let lines: Vec<Line> = laps
                .iter()
                .map(|&(n, source)| {
                    let rec = r.laps.iter().find(|l| l.lap == n);
                    Line {
                        lap: n,
                        time_s: rec.and_then(|l| l.time_s),
                        pit: rec.is_some_and(|l| l.pit),
                        source,
                    }
                })
                .collect();
            match fmt {
                Format::Json => crate::out::json(&lines)?,
                Format::Text => {
                    println!("{} | {}", r.id, r.track.as_deref().unwrap_or("--"));
                    for l in &lines {
                        println!(
                            "lap {} {}{}{}",
                            l.lap,
                            l.time_s.map_or("--".into(), fmt_lap),
                            if l.pit { " pit" } else { "" },
                            if l.source == lap::Source::Trace {
                                " (trace)"
                            } else {
                                ""
                            }
                        );
                    }
                }
            }
        }
        LabCmd::Stats {
            lap: s,
            channels,
            math: texts,
        } => {
            let (defs, given) = math(store, &texts)?;
            let keys: Vec<String> = if channels.is_empty() {
                STATS
                    .iter()
                    .map(|k| k.to_string())
                    .chain(given.iter().map(|d| d.name.clone()))
                    .collect()
            } else {
                channels
            };
            let mut want: Vec<&str> = keys.iter().map(String::as_str).collect();
            want.extend(["throttle_pct", "brake_pct", "gear"]);
            let l = load_math(store, &s, &want, &defs)?;
            #[derive(serde::Serialize)]
            struct Out {
                session: String,
                lap: i32,
                time_s: Option<f64>,
                channels: Vec<(String, Option<stats::Stats>)>,
                pedals: Option<stats::Pedals>,
            }
            let out = Out {
                session: l.session.clone(),
                lap: l.lap,
                time_s: l.time_s,
                channels: keys
                    .iter()
                    .map(|k| (k.clone(), l.channel(k).and_then(stats::stats)))
                    .collect(),
                pedals: stats::pedals(&l),
            };
            match fmt {
                Format::Json => crate::out::json(&out)?,
                Format::Text => {
                    println!(
                        "{} lap {} {}",
                        out.session,
                        out.lap,
                        out.time_s.map_or("--".into(), fmt_lap)
                    );
                    for (k, s) in &out.channels {
                        let info = vr_lab::channels::info(k);
                        match s {
                            None => println!("{} ({k}): no data", info.label),
                            Some(s) => println!(
                                "{} ({k}{}): min {} p5 {} median {} mean {} p95 {} max {}",
                                info.label,
                                if info.unit.is_empty() {
                                    String::new()
                                } else {
                                    format!(", {}", info.unit)
                                },
                                num(s.min, 2),
                                num(s.p05, 2),
                                num(s.p50, 2),
                                num(s.mean, 2),
                                num(s.p95, 2),
                                num(s.max, 2)
                            ),
                        }
                    }
                    if let Some(p) = &out.pedals {
                        println!(
                            "pedals: full throttle {:.0}% | braking {:.0}% | coasting {:.0}% | both {:.0}% | gear changes {}",
                            p.full_throttle * 100.0,
                            p.braking * 100.0,
                            p.coasting * 100.0,
                            p.overlap * 100.0,
                            p.gear_changes
                        );
                    }
                }
            }
        }
        LabCmd::Histogram {
            lap: s,
            channel,
            bins,
            from,
            to,
            math: texts,
        } => {
            let l = load_math(store, &s, &[channel.as_str()], &math(store, &texts)?.0)?;
            let values = l
                .channel(&channel)
                .with_context(|| format!("lap {} has no {channel}", l.lap))?;
            // The bands over what was asked, the rest from the values.
            let range = stats::stats(values).map(|s| (from.unwrap_or(s.min), to.unwrap_or(s.max)));
            if let Some((lo, hi)) = range.filter(|(lo, hi)| hi <= lo) {
                anyhow::bail!("the range {lo} .. {hi} is empty: --to must be above --from");
            }
            anyhow::ensure!(bins > 0, "--bins must be at least 1");
            let h = stats::histogram(values, bins, range);
            match fmt {
                Format::Json => crate::out::json(&h)?,
                Format::Text => {
                    let info = vr_lab::channels::info(&channel);
                    println!("{} ({channel}) lap {}", info.label, l.lap);
                    for b in &h {
                        let bar = "#".repeat((b.share * 100.0).round() as usize);
                        println!(
                            "{:>9} .. {:<9} {:>5.1}% {bar}",
                            num(b.from, 3),
                            num(b.to, 3),
                            b.share * 100.0
                        );
                    }
                }
            }
        }
        LabCmd::Sheet { session, columns } => {
            let sheet = vr_lab::sheet::sheet(store, &session)?;
            // The columns kept in the studio (those of a corner this track
            // has), then those asked for.
            let mut wanted: Vec<_> = vr_lab::report::load(store.dir())
                .map_err(anyhow::Error::msg)?
                .into_iter()
                .filter(|c| vr_lab::report::range(&sheet, c.corner.as_deref()).is_some())
                .collect();
            for c in &columns {
                let c = vr_lab::report::Column::parse(c)?;
                if !wanted.contains(&c) {
                    wanted.push(c);
                }
            }
            let columns = wanted
                .iter()
                .map(|c| vr_lab::report::column(store, &sheet, c))
                .collect::<anyhow::Result<Vec<_>>>()?;
            match fmt {
                // The sheet as it always is, the columns asked for beside
                // its fields.
                Format::Json if columns.is_empty() => crate::out::json(&sheet)?,
                Format::Json => {
                    let mut v = serde_json::to_value(&sheet)?;
                    v["columns"] = serde_json::to_value(&columns)?;
                    crate::out::json(&v)?
                }
                Format::Text => print!("{}{}", sheet_text(&sheet), columns_text(&columns)),
            }
        }
        LabCmd::Pace { session } => {
            let sheet = vr_lab::sheet::sheet(store, &session)?;
            let p = vr_lab::pace::pace(&sheet.rows).with_context(|| {
                format!(
                    "fewer than {} clean laps after the first",
                    vr_lab::pace::MIN_LAPS
                )
            })?;
            #[derive(serde::Serialize)]
            struct Out<'a> {
                #[serde(flatten)]
                pace: &'a vr_lab::pace::Pace,
                notes: Vec<String>,
            }
            match fmt {
                Format::Json => crate::out::json(&Out {
                    pace: &p,
                    notes: vr_lab::pace::notes(&p),
                })?,
                Format::Text => print!("{}", pace_text(&p)),
            }
        }
        LabCmd::Exits { laps } => {
            let data: Vec<lap::LapData> = laps
                .iter()
                .map(|s| load(store, s, &lap::Want::default()))
                .collect::<anyhow::Result<_>>()?;
            let reference = &data[0];
            let record = store.find(&reference.session)?;
            let o = in_common(&data)?;
            let segs = compare::segments(record.track.as_deref(), reference.length_m);
            let exits = vr_lab::exit::exits(&o, &vr_lab::brake::zones(&o, &segs, 0), 0);
            #[derive(serde::Serialize)]
            struct Out<'a> {
                exits: &'a [vr_lab::exit::Exit],
                /// Per lap, per exit: the part lost most in and what to do.
                advice: Vec<Vec<Option<vr_lab::brake::Advice>>>,
            }
            let out = Out {
                exits: &exits,
                advice: (0..data.len())
                    .map(|i| exits.iter().map(|e| vr_lab::exit::advice(e, i)).collect())
                    .collect(),
            };
            match fmt {
                Format::Json => crate::out::json(&out)?,
                Format::Text => print!("{}", exits_text(out.exits, &out.advice)),
            }
        }
        LabCmd::Platform { laps } => {
            let data: Vec<lap::LapData> = laps
                .iter()
                .map(|s| load(store, s, &lap::Want::default()))
                .collect::<anyhow::Result<_>>()?;
            let refs: Vec<&lap::LapData> = data.iter().collect();
            let p = vr_lab::platform::platform(&refs)
                .context("the laps have no ride heights or damper speeds")?;
            #[derive(serde::Serialize)]
            struct Out<'a> {
                #[serde(flatten)]
                platform: &'a vr_lab::platform::Platform,
                changes: Vec<vr_lab::platform::Change>,
            }
            let out = Out {
                platform: &p,
                changes: vr_lab::platform::changes(&p),
            };
            match fmt {
                Format::Json => crate::out::json(&out)?,
                Format::Text => print!("{}", platform_text(&p, &out.changes)),
            }
        }
        LabCmd::Shifts { laps } => {
            let data: Vec<lap::LapData> = laps
                .iter()
                .map(|s| load(store, s, &lap::Want::default()))
                .collect::<anyhow::Result<_>>()?;
            let refs: Vec<&lap::LapData> = data.iter().collect();
            let pool = vr_lab::shift::pool(store, &data[0].session);
            let g = vr_lab::shift::gearing(
                &refs,
                usize::from(refs.len() > 1),
                Some((&data[0].session, &pool)),
            )
            .context("the laps have no gears and revs")?;
            match fmt {
                Format::Json => crate::out::json(&g)?,
                Format::Text => print!("{}", g.to_text()),
            }
        }
        LabCmd::Tyres { laps } => {
            let data: Vec<lap::LapData> = laps
                .iter()
                .map(|s| load(store, s, &lap::Want::default()))
                .collect::<anyhow::Result<_>>()?;
            let refs: Vec<&lap::LapData> = data.iter().collect();
            let each = vr_lab::tyres::tyres(&refs);
            let all = vr_lab::tyres::overall(&each);
            #[derive(serde::Serialize)]
            struct Out {
                laps: Vec<vr_lab::tyres::LapTyres>,
                /// Over all the laps, in the order lf, rf, lr, rr.
                all: [Option<vr_lab::tyres::Tyre>; 4],
                changes: Vec<vr_lab::tyres::Change>,
            }
            let out = Out {
                changes: vr_lab::tyres::changes(&all),
                laps: each,
                all,
            };
            match fmt {
                Format::Json => crate::out::json(&out)?,
                Format::Text => print!("{}", tyres_text(&out.laps, &out.changes)),
            }
        }
        LabCmd::Lines { laps } => {
            let data: Vec<lap::LapData> = laps
                .iter()
                .map(|s| load(store, s, &lap::Want::default()).map(vr_lab::line::with_line))
                .collect::<anyhow::Result<_>>()?;
            let reference = &data[0];
            let record = store.find(&reference.session)?;
            let o = in_common(&data)?;
            let segs = compare::segments(record.track.as_deref(), reference.length_m);
            let lines = vr_lab::line::lines(&o, &vr_lab::brake::zones(&o, &segs, 0), 0);
            #[derive(serde::Serialize)]
            struct Out<'a> {
                lines: &'a [vr_lab::line::CornerLine],
                /// Per lap, per corner: what to do with the line.
                advice: Vec<Vec<Option<String>>>,
            }
            let out = Out {
                lines: &lines,
                advice: (0..data.len())
                    .map(|i| lines.iter().map(|c| vr_lab::line::advice(c, i)).collect())
                    .collect(),
            };
            match fmt {
                Format::Json => crate::out::json(&out)?,
                Format::Text => print!("{}", lines_text(out.lines, &out.advice)),
            }
        }
        LabCmd::Balance { laps } => {
            let data: Vec<lap::LapData> = laps
                .iter()
                .map(|s| load(store, s, &lap::Want::default()))
                .collect::<anyhow::Result<_>>()?;
            let reference = &data[0];
            let record = store.find(&reference.session)?;
            let o = in_common(&data)?;
            let segs = compare::segments(record.track.as_deref(), reference.length_m);
            let zones = vr_lab::brake::zones(&o, &segs, 0);
            let b = vr_lab::balance::balance(&o, &zones, 0)
                .context("the first lap has no steering, yaw rate, speed and lateral G to fit")?;
            #[derive(serde::Serialize)]
            struct Out<'a> {
                #[serde(flatten)]
                balance: &'a vr_lab::balance::Balance,
                /// Per lap: the parts (index into the phases, and whether
                /// more understeer) that differ in most corners.
                shifts: Vec<Vec<(usize, bool)>>,
                /// Per lap, per corner: the part steered most differently,
                /// leaving out the lap's shifts.
                advice: Vec<Vec<Option<(&'static str, String)>>>,
            }
            let out = Out {
                balance: &b,
                shifts: (0..data.len())
                    .map(|i| vr_lab::balance::shifts(&b.corners, i))
                    .collect(),
                advice: (0..data.len())
                    .map(|i| {
                        let skip = vr_lab::balance::shifts(&b.corners, i);
                        b.corners
                            .iter()
                            .map(|c| vr_lab::balance::advice(c, i, &skip))
                            .collect()
                    })
                    .collect(),
            };
            match fmt {
                Format::Json => crate::out::json(&out)?,
                Format::Text => print!("{}", balance_text(&b, &out.shifts, &out.advice)),
            }
        }
        LabCmd::Brake { laps } => {
            let data: Vec<lap::LapData> = laps
                .iter()
                .map(|s| load(store, s, &lap::Want::default()))
                .collect::<anyhow::Result<_>>()?;
            let reference = &data[0];
            let record = store.find(&reference.session)?;
            let o = in_common(&data)?;
            let segs = compare::segments(record.track.as_deref(), reference.length_m);
            let zones = vr_lab::brake::zones(&o, &segs, 0);
            let bias = record
                .setup
                .as_ref()
                .and_then(|s| vr_lab::brake::setup_bias(&vr_lab::setup::setup_rows(s, None)));
            #[derive(serde::Serialize)]
            struct Lap {
                session: String,
                lap: i32,
                advice: Vec<(String, Option<vr_lab::brake::Advice>)>,
            }
            #[derive(serde::Serialize)]
            struct Out<'a> {
                zones: &'a [vr_lab::brake::Zone],
                laps: Vec<Lap>,
                bias: Option<vr_lab::brake::BiasTrial>,
            }
            let out = Out {
                bias: vr_lab::brake::try_bias(&zones, bias),
                zones: &zones,
                laps: data
                    .iter()
                    .enumerate()
                    .map(|(i, l)| Lap {
                        session: l.session.clone(),
                        lap: l.lap,
                        advice: zones
                            .iter()
                            .map(|z| (z.corner.clone(), vr_lab::brake::advice(z, i)))
                            .collect(),
                    })
                    .collect(),
            };
            match fmt {
                Format::Json => crate::out::json(&out)?,
                Format::Text => print!(
                    "{}",
                    brake_text(
                        out.zones,
                        &out.laps.iter().map(|l| &l.advice).collect::<Vec<_>>(),
                        out.bias.as_ref()
                    )
                ),
            }
        }
        LabCmd::Compare { laps } => {
            let want = lap::Want::only(&["speed_kmh", "brake_pct", "throttle_pct"]);
            let data: Vec<lap::LapData> = laps
                .iter()
                .map(|s| load(store, s, &want))
                .collect::<anyhow::Result<_>>()?;
            let reference = &data[0];
            let track = store.find(&reference.session)?.track;
            let o = in_common(&data)?;
            let segs = compare::segments(track.as_deref(), reference.length_m);
            let rows = compare::by_segment(&o, &segs, 0);
            let ideal = compare::ideal(&rows);
            let total: Vec<f64> = o
                .laps
                .iter()
                .map(|l| {
                    compare::delta(&o.laps[0], l)
                        .last()
                        .copied()
                        .unwrap_or(f64::NAN)
                })
                .collect();
            #[derive(serde::Serialize)]
            struct Out<'a> {
                laps: Vec<(String, i32, Option<f64>)>,
                /// Behind the first at the end of the common distance.
                delta_s: Vec<f64>,
                segments: &'a [compare::SegmentRow],
                ideal: Option<compare::Ideal>,
            }
            let out = Out {
                laps: data
                    .iter()
                    .map(|l| (l.session.clone(), l.lap, l.time_s))
                    .collect(),
                delta_s: total,
                segments: &rows,
                ideal,
            };
            match fmt {
                Format::Json => crate::out::json(&out)?,
                Format::Text => {
                    let names: Vec<String> = data
                        .iter()
                        .map(|l| format!("lap {} {}", l.lap, l.time_s.map_or("--".into(), fmt_lap)))
                        .collect();
                    println!("reference {} | {}", names[0], names[1..].join(" | "));
                    for r in &rows {
                        let base = &r.laps[0];
                        let moved = |a: Option<f64>, b: Option<f64>, what: &str| match (a, b) {
                            (Some(a), Some(b)) if (a - b).abs() >= 1.0 => {
                                format!(" {what} {:+.0}m", a - b)
                            }
                            _ => String::new(),
                        };
                        let cells: Vec<String> = r.laps[1..]
                            .iter()
                            .map(|l| {
                                format!(
                                    "{}s min {}{}{}",
                                    vr_lab::targets::signed(l.delta_s),
                                    l.min_kmh.map_or("--".into(), |v| num(v, 0)),
                                    moved(l.brake_m, base.brake_m, "brake"),
                                    moved(l.throttle_m, base.throttle_m, "throttle")
                                )
                            })
                            .collect();
                        println!(
                            "{} {:.0}-{:.0} m: {:.3}s min {} | {}",
                            r.segment.name,
                            r.segment.from_m,
                            r.segment.to_m,
                            r.laps[0].time_s,
                            r.laps[0].min_kmh.map_or("--".into(), |v| num(v, 0)),
                            cells.join(" | ")
                        );
                    }
                    let behind: Vec<String> = out.delta_s[1..]
                        .iter()
                        .map(|d| format!("{}s", vr_lab::targets::signed(*d)))
                        .collect();
                    println!("total: {}", behind.join(" | "));
                    if let Some(i) = &out.ideal {
                        println!("ideal (best of each part): {}", fmt_lap(i.time_s));
                    }
                }
            }
        }
        LabCmd::Trace {
            laps,
            channels,
            step,
            math: texts,
        } => {
            let (defs, given) = math(store, &texts)?;
            let keys: Vec<&str> = if channels.is_empty() {
                vr_lab::channels::DEFAULT
                    .iter()
                    .copied()
                    .chain(given.iter().map(|d| d.name.as_str()))
                    .collect()
            } else {
                channels.iter().map(String::as_str).collect()
            };
            let data: Vec<lap::LapData> = laps
                .iter()
                .map(|s| load_math(store, s, &keys, &defs))
                .collect::<anyhow::Result<_>>()?;
            let o = compare::overlay(&data, step.max(0.1));
            let deltas: Vec<Vec<f64>> = o
                .laps
                .iter()
                .map(|l| compare::delta(&o.laps[0], l))
                .collect();
            match fmt {
                Format::Json => {
                    #[derive(serde::Serialize)]
                    struct Out<'a> {
                        overlay: &'a compare::Overlay,
                        delta_s: &'a [Vec<f64>],
                    }
                    crate::out::json(&Out {
                        overlay: &o,
                        delta_s: &deltas,
                    })?
                }
                Format::Text => {
                    let mut head = vec!["m".to_string()];
                    for l in &o.laps {
                        for k in &keys {
                            head.push(format!("{}:{}", l.lap, k));
                        }
                        head.push(format!("{}:delta_s", l.lap));
                    }
                    println!("{}", head.join(" "));
                    for (i, m) in o.grid.iter().enumerate() {
                        let mut row = vec![num(*m, 0)];
                        for (j, l) in o.laps.iter().enumerate() {
                            for k in &keys {
                                row.push(l.channels.get(*k).map_or("--".into(), |v| num(v[i], 2)));
                            }
                            row.push(num(deltas[j][i], 3));
                        }
                        println!("{}", row.join(" "));
                    }
                }
            }
        }
        LabCmd::Outings { sessions } => {
            let mut ids: Vec<String> = Vec::new();
            for s in &sessions {
                ids.push(store.find(s)?.id);
            }
            // One run: every run like it as well, the newest first.
            if let [one] = ids.as_slice() {
                let r = store.find(one)?;
                ids.extend(vr_lab::race::runs_like(store, &r).into_iter().map(|r| r.id));
            }
            let sheets = ids
                .iter()
                .map(|id| vr_lab::sheet::sheet(store, id))
                .collect::<anyhow::Result<Vec<_>>>()?;
            let runs: Vec<vr_lab::outing::Outing> =
                sheets.iter().map(vr_lab::outing::outing).collect();
            let corners = shared_corners(&sheets);
            let lines = vr_lab::outing::lines(&runs, &corners);
            match fmt {
                Format::Json => {
                    #[derive(serde::Serialize)]
                    struct Out<'a> {
                        outings: &'a [vr_lab::outing::Outing],
                        lines: &'a [vr_lab::outing::Line],
                    }
                    crate::out::json(&Out {
                        outings: &runs,
                        lines: &lines,
                    })?
                }
                Format::Text => print!("{}", outings_text(&ids, &lines)),
            }
        }
        LabCmd::Export {
            laps,
            channels,
            step,
            out,
        } => {
            let (defs, _) = math(store, &[])?;
            let data: Vec<lap::LapData> = laps
                .iter()
                .map(|s| {
                    if channels.is_empty() {
                        load(store, s, &lap::Want::default())
                    } else {
                        let keys: Vec<&str> = channels.iter().map(String::as_str).collect();
                        load_math(store, s, &keys, &defs)
                    }
                })
                .collect::<anyhow::Result<_>>()?;
            let keys: Vec<String> = if channels.is_empty() {
                let mut all: Vec<String> = data
                    .iter()
                    .flat_map(|d| d.channels.keys().cloned())
                    .collect();
                all.sort();
                all.dedup();
                all
            } else {
                channels
            };
            let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
            let o = in_common(&data).map(|_| compare::overlay(&data, step.max(0.1)))?;
            let names: Vec<String> = laps.clone();
            let text = compare::csv(&o, &names, &keys);
            match out {
                Some(path) => {
                    std::fs::write(&path, &text).with_context(|| format!("{}", path.display()))?;
                    println!("{} ({} rows)", path.display(), o.grid.len());
                }
                None => print!("{text}"),
            }
        }
        LabCmd::Motec { session, hz, out } => {
            let id = store.find(&session)?.id;
            let log = vr_lab::ld::session(store, &id, hz.max(1))?;
            let path = out.unwrap_or_else(|| std::path::PathBuf::from(format!("{id}.ld")));
            std::fs::write(&path, vr_lab::ld::write(&log))
                .with_context(|| format!("{}", path.display()))?;
            let beacons = path.with_extension("ldx");
            std::fs::write(&beacons, vr_lab::ld::ldx(&log))
                .with_context(|| format!("{}", beacons.display()))?;
            println!(
                "{} ({} channels, {} laps, {} Hz)",
                path.display(),
                log.channels.len(),
                log.laps.len(),
                log.hz
            );
        }
        LabCmd::Board {
            cmd: BoardCmd::Catalog,
        } => crate::out::json(&vr_lab::board::catalog())?,
        LabCmd::Board {
            cmd: BoardCmd::Check { file, session },
        } => {
            let answer = match file {
                Some(f) => {
                    std::fs::read_to_string(&f).with_context(|| format!("{}", f.display()))?
                }
                None => std::io::read_to_string(std::io::stdin())?,
            };
            let mut known: Vec<String> =
                vr_lab::channels::all().into_iter().map(|c| c.key).collect();
            let kept = vr_lab::math::load(store.dir()).map_err(anyhow::Error::msg)?;
            known.extend(kept.into_iter().map(|d| d.name));
            match vr_lab::board::check(&answer, &known) {
                Ok(board) => {
                    if let Some(session) = session {
                        // The laps of the record, as the studio finds them.
                        let open = store.find(&session)?;
                        let has = |r: &vr_lab::board::LapRef| match r {
                            vr_lab::board::LapRef::Lap(n) => open.laps.iter().any(|l| l.lap == *n),
                            vr_lab::board::LapRef::Best => {
                                vr_lab::race::best_clean(&open).is_some()
                            }
                            vr_lab::board::LapRef::Of(s, n) => store
                                .find(s)
                                .is_ok_and(|o| o.laps.iter().any(|l| l.lap == *n)),
                        };
                        let gone = vr_lab::board::missing(&board, has);
                        if !gone.is_empty() {
                            bail!("{}", gone.join("\n"));
                        }
                    }
                    let surfaces: Vec<serde_json::Value> = board
                        .surfaces
                        .iter()
                        .map(|s| {
                            serde_json::json!({
                                "surface": s.id,
                                "title": s.title,
                                "components": s.components.len(),
                            })
                        })
                        .collect();
                    match fmt {
                        Format::Json => crate::out::json(&surfaces)?,
                        Format::Text => {
                            for s in &board.surfaces {
                                println!(
                                    "ok: {} ({}) {} components",
                                    s.id,
                                    s.title.as_deref().unwrap_or("no title"),
                                    s.components.len()
                                );
                            }
                        }
                    }
                }
                Err(wrong) => bail!("{}", wrong.join("\n")),
            }
        }
        LabCmd::Math { add, remove } => {
            let mut kept = vr_lab::math::load(store.dir()).map_err(anyhow::Error::msg)?;
            if !add.is_empty() || !remove.is_empty() {
                let given = vr_lab::math::definitions(&add).map_err(anyhow::Error::msg)?;
                kept.retain(|d| !remove.contains(&d.name));
                kept = vr_lab::math::merge(kept, &given);
                vr_lab::math::save(store.dir(), &kept)?;
            }
            let texts: Vec<&str> = kept.iter().map(|d| d.text.as_str()).collect();
            match fmt {
                Format::Json => crate::out::json(&texts)?,
                Format::Text => {
                    for t in texts {
                        println!("{t}");
                    }
                }
            }
        }
        LabCmd::Corners {
            session,
            name,
            join,
            drop,
            again,
            lap: from,
        } => {
            use vr_lab::track::Edit;
            let mut edits = Vec::new();
            for s in &name {
                let (a, b) = s
                    .split_once('=')
                    .context("--name takes OLD=NEW: T3=Eau Rouge")?;
                edits.push(Edit::Name(a.trim().into(), b.trim().into()));
            }
            for s in &join {
                let (a, b) = s
                    .split_once('+')
                    .context("--join takes FIRST+NEXT: T3+T4")?;
                edits.push(Edit::Merge(a.trim().into(), b.trim().into()));
            }
            edits.extend(drop.iter().map(|d| Edit::Drop(d.trim().into())));
            let r = store.find(&session)?;
            let Some(track) = r.track.clone() else {
                bail!("{} has no track named", r.id);
            };
            let Some((best, _)) = vr_lab::race::best_counted(&r) else {
                bail!("{} has no lap that counts to read the track off", r.id);
            };
            // Reading the best lap teaches the corners, read off it the
            // first time.
            let want = lap::Want::only(&["speed_kmh", "yaw_dps", "throttle_pct"]);
            let length = lap::load(store, &r.id, best, &want)?.length_m;
            if again {
                vr_lab::track::again(store, &r, from).map_err(anyhow::Error::msg)?;
            }
            if !edits.is_empty() {
                vr_lab::track::change(store, &track, length, &edits).map_err(anyhow::Error::msg)?;
            }
            let bends = vr_engine::tracks::bends(&track, length).unwrap_or_default();
            let mut c = vr_lab::track::Corners::new(
                &track,
                length,
                vr_engine::tracks::read_off(&track, length),
                store.corners_file(&track, length),
                bends,
            );
            c.read_from = vr_lab::track::kept_from(store, &track, length);
            match fmt {
                Format::Json => crate::out::json(&c)?,
                Format::Text => print!("{}", corners_text(&c)),
            }
        }
        LabCmd::Rival { session, number } => {
            let r = store.find(&session)?;
            let Some(v) = vr_lab::race::rival(&r, &number) else {
                let cars: Vec<&str> = r.others.iter().map(|c| c.car.number.as_str()).collect();
                bail!("no car {number} in the race: there are {}", cars.join(", "));
            };
            match fmt {
                Format::Json => crate::out::json(&v)?,
                Format::Text => print!("{}", rival_text(&v)),
            }
        }
        LabCmd::Spread { session, corner } => {
            let sheet = vr_lab::sheet::sheet(store, &session)?;
            if sheet.corner_names.is_empty() {
                bail!("the track of {} has no corners", sheet.session);
            }
            let spreads = match corner {
                Some(c) => vec![vr_lab::report::corner_spread(store, &sheet, &c)?],
                None => {
                    let names: Vec<&str> = sheet.corner_names.iter().map(String::as_str).collect();
                    vr_lab::report::spreads(store, &sheet, &names)
                }
            };
            match fmt {
                Format::Json => crate::out::json(&spreads)?,
                Format::Text => print!("{}", spread_text(&spreads)),
            }
        }
        LabCmd::Targets {
            session,
            add,
            remove,
        } => {
            let r = store.find(&session)?;
            let mut targets =
                vr_lab::targets::load(store.dir(), &r.id).map_err(anyhow::Error::msg)?;
            if !add.is_empty() || !remove.is_empty() {
                for k in &remove {
                    if *k == 0 || *k > targets.len() {
                        bail!("no target {k}: there are {}", targets.len());
                    }
                }
                let mut k = 0;
                targets.retain(|_| {
                    k += 1;
                    !remove.contains(&k)
                });
                targets.extend(add.iter().map(|t| t.trim().to_string()));
                vr_lab::targets::save(store.dir(), &r.id, &targets)?;
            }
            // What was set after the run before, read against this one.
            let before = vr_lab::race::last_run(store, &r);
            let follow_ups = match &before {
                Some(b) => {
                    let set =
                        vr_lab::targets::load(store.dir(), &b.id).map_err(anyhow::Error::msg)?;
                    if set.is_empty() {
                        Vec::new()
                    } else {
                        let now = vr_lab::sheet::sheet(store, &r.id)?;
                        let then = vr_lab::sheet::sheet(store, &b.id)?;
                        let mut f = vr_lab::targets::follow(
                            &set,
                            &now.corner_names,
                            &vr_lab::outing::outing(&then),
                            &vr_lab::outing::outing(&now),
                            &vr_lab::pace::corner_spread(&now.rows),
                        );
                        let want = vr_lab::lap::Want::only(&vr_lab::targets::MEASURED);
                        vr_lab::targets::measure(&then, &now, &mut f, |id, n| {
                            vr_lab::lap::load(store, id, n, &want).ok()
                        });
                        f
                    }
                }
                None => Vec::new(),
            };
            match fmt {
                Format::Json => {
                    #[derive(serde::Serialize)]
                    struct Out<'a> {
                        targets: &'a [String],
                        before: Option<&'a str>,
                        follow_ups: &'a [vr_lab::targets::FollowUp],
                    }
                    crate::out::json(&Out {
                        targets: &targets,
                        before: before.as_ref().map(|b| b.id.as_str()),
                        follow_ups: &follow_ups,
                    })?
                }
                Format::Text => print!(
                    "{}",
                    targets_text(
                        &targets,
                        before.as_ref().map(|b| b.id.as_str()),
                        &follow_ups
                    )
                ),
            }
        }
        LabCmd::Notes {
            session,
            add,
            remove,
        } => {
            let id = store.find(&session)?.id;
            let mut notes = vr_lab::notes::load(store.dir(), &id).map_err(anyhow::Error::msg)?;
            if !add.is_empty() || !remove.is_empty() {
                for k in &remove {
                    if *k == 0 || *k > notes.len() {
                        bail!("no note {k}: there are {}", notes.len());
                    }
                }
                let mut k = 0;
                notes.retain(|_| {
                    k += 1;
                    !remove.contains(&k)
                });
                for a in &add {
                    notes.push(vr_lab::notes::Note::parse(a).map_err(anyhow::Error::msg)?);
                }
                vr_lab::notes::save(store.dir(), &id, &notes)?;
                vr_lab::notes::sort(&mut notes);
            }
            match fmt {
                Format::Json => crate::out::json(&notes)?,
                Format::Text => print!("{}", notes_text(&notes)),
            }
        }
    }
    Ok(())
}

/// The laps on one metre grid over the distance they all have.
fn in_common(data: &[lap::LapData]) -> anyhow::Result<compare::Overlay> {
    let o = compare::overlay(data, 1.0);
    if o.grid.len() < 2 {
        bail!("the laps have no distance in common");
    }
    Ok(o)
}

/// The corners runs are compared by: their names when every run has the
/// same ones, else none.
fn shared_corners(sheets: &[vr_lab::Sheet]) -> Vec<String> {
    match sheets.split_first() {
        Some((a, rest)) if rest.iter().all(|s| s.corner_names == a.corner_names) => {
            a.corner_names.clone()
        }
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_are_compared_by_corner_only_when_all_name_the_same() {
        let named = |names: &[&str]| vr_lab::Sheet {
            corner_names: names.iter().map(|n| n.to_string()).collect(),
            ..vr_lab::sheet::of("s", Vec::new())
        };
        assert!(shared_corners(&[]).is_empty());
        assert_eq!(shared_corners(&[named(&["T1"])]), ["T1"]);
        assert_eq!(
            shared_corners(&[named(&["T1", "T2"]), named(&["T1", "T2"])]),
            ["T1", "T2"]
        );
        assert!(shared_corners(&[named(&["T1", "T2"]), named(&["T1"])]).is_empty());
    }

    #[test]
    fn two_runs_tell_a_change_of_time_or_that_it_is_inside_the_spread() {
        let line = |label: &str, values: [f64; 2], lower_better, noise| vr_lab::outing::Line {
            label: label.into(),
            unit: "s",
            values: values.map(Some).to_vec(),
            places: 3,
            lower_better,
            noise,
        };
        let lines = [
            line("ベスト", [89.5, 90.0], true, Some(0.2)),
            line("T1", [10.0, 10.1], true, Some(0.2)),
            line("T2", [10.0, 10.0], true, None),
            line("気温", [21.0, 22.0], false, None),
        ];
        let ids = ["now".to_string(), "then".to_string()];
        assert_eq!(
            outings_text(&ids, &lines),
            "runs now | then\n\
             ベスト s: 89.500 | 90.000（速くなった）\n\
             T1 s: 10.000 | 10.100（ばらつきの範囲内）\n\
             T2 s: 10.000 | 10.000\n\
             気温 s: 21.000 | 22.000\n"
        );
        // More than two runs: figures only.
        let mut three = lines[0].clone();
        three.values.push(Some(91.0));
        assert_eq!(
            outings_text(&ids, &[three]),
            "runs now | then\nベスト s: 89.500 | 90.000 | 91.000\n"
        );
    }

    #[test]
    fn laps_are_compared_over_two_metres_at_least() {
        let lap = |end: f64| lap::LapData {
            session: "s".into(),
            lap: 1,
            time_s: Some(1.0),
            length_m: end,
            source: lap::Source::Lake,
            distance: vec![0.0, end],
            time: vec![0.0, 1.0],
            channels: Default::default(),
            x: vec![],
            y: vec![],
        };
        assert_eq!(in_common(&[lap(10.0), lap(1.0)]).unwrap().grid, [0.0, 1.0]);
        let short = in_common(&[lap(10.0), lap(0.5)]).unwrap_err();
        assert_eq!(short.to_string(), "the laps have no distance in common");
        assert!(in_common(&[]).is_err());
    }

    #[test]
    fn the_pace_is_a_line_per_lap_then_the_lines_and_the_notes() {
        let lap = |lap, time_s, fuel: Option<f64>| vr_lab::pace::PaceLap {
            lap,
            time_s,
            fuel_kg: fuel,
            corrected_s: fuel.map(|f| time_s - f * 0.03),
        };
        let p = vr_lab::pace::Pace {
            laps: vec![lap(2, 90.5, Some(4.0)), lap(3, 90.6, None)],
            raw_slope_s: 0.1,
            fade_s: Some(0.12),
            spread_s: 0.04,
            sector_spread_s: vec![Some(0.011), None],
            corner_spread_s: Vec::new(),
            sec_per_kg: 0.03,
        };
        assert_eq!(
            pace_text(&p),
            "lap time / fuel over the last (kg) / at the last lap's fuel (0.030 s a kg)\n  \
             lap 2 1:30.500 / 4.0 / 1:30.380\n  \
             lap 3 1:30.600 / -- / --\n\
             a lap: raw +0.100 s, fuel out +0.120 s | spread 0.040 s, sectors 0.011 / --\n\
             タイヤのたれ 1 周 +0.12 秒（燃料補正後。見かけは +0.10 秒）。考えられる原因は空気圧・キャンバー・立ち上がりの空転\n"
        );
    }

    #[test]
    fn a_lap_is_named_by_its_session_and_number() {
        assert_eq!(spec("last:5").unwrap(), ("last".into(), 5));
        assert_eq!(
            spec("20260101-000000-race-x:12").unwrap(),
            ("20260101-000000-race-x".into(), 12)
        );
        assert!(spec("last").is_err());
        assert!(spec("last:x").is_err());
    }

    #[test]
    fn the_sheet_is_a_line_per_lap() {
        let row = |lap, time: Option<f64>, pit| vr_lab::SheetRow {
            lap,
            time_s: time,
            gap_s: time.map(|t| t - 90.0),
            sectors: vec![Some(30.0), Some(29.5), time.map(|t| t - 59.5)],
            corners: Vec::new(),
            bends: Vec::new(),
            top_kmh: Some(251.4),
            min_kmh: Some(78.6),
            full_throttle: Some(0.555),
            braking: Some(0.124),
            coasting: Some(0.0456),
            fuel_l: Some(2.512),
            tyres_c: Some([88.4, 90.0, 80.2, 81.0]),
            pressures_kpa: None,
            slides_m: None,
            slid_most: None,
            pit,
            invalid: lap == 3,
            caution: lap == 3,
            incident: false,
            first: lap == 2,
            clean: !pit,
        };
        let mut bare = row(4, None, false);
        bare.top_kmh = None;
        bare.tyres_c = None;
        bare.full_throttle = None;
        bare.braking = None;
        bare.coasting = None;
        let mut slid = row(3, Some(91.25), true);
        slid.slides_m = Some([1.0, 0.0, 12.4]);
        let mut s = vr_lab::Sheet {
            session: "s".into(),
            rows: vec![row(2, Some(90.0), false), slid, bare],
            best_s: Some(90.0),
            sector_starts: vr_lab::sheet::THIRDS.to_vec(),
            game_sectors: false,
            best_sectors: vec![Some(30.0), Some(29.5), Some(30.5)],
            ideal_s: Some(90.0),
            corner_names: Vec::new(),
            corner_starts: Vec::new(),
            best_corners: Vec::new(),
            bend_spans: Vec::new(),
            best_bends: Vec::new(),
            air_c: None,
            track_c: None,
            stops: Vec::new(),
            ideal_by_corner_s: Some(89.5),
        };
        assert_eq!(
            sheet_text(&s),
            "s\n\
             lap 2 1:30.000 +0.000 | S 30.000 29.500 30.500 | top 251 min 79 | full 55.5% brake 12.4% coast 4.6% | fuel 2.51 | tyres 88/90/80/81 | first\n\
             lap 3 1:31.250 +1.250 | S 30.000 29.500 31.750 | top 251 min 79 | full 55.5% brake 12.4% coast 4.6% | fuel 2.51 | tyres 88/90/80/81 | slid lock front 1 rear 0 spin 12 m | pit invalid caution\n\
             lap 4 -- -- | S 30.000 29.500 -- | top -- min 79 | full -- brake -- coast -- | fuel 2.51 | tyres --\n\
             best 1:30.000 | best sectors 30.000 29.500 30.500 | ideal 1:30.000 | ideal by corner 1:29.500\n"
        );
        s.game_sectors = true;
        assert!(sheet_text(&s).starts_with("s | game sectors\nlap 2 "));
        // A named track: the corners in a block of their own.
        s.corner_names = vec!["T1".into(), "T2".into()];
        s.best_corners = vec![Some(10.0), Some(20.0)];
        for (r, c) in s.rows.iter_mut().zip([
            [Some(10.0), Some(20.0)],
            [Some(11.0), Some(21.0)],
            [Some(10.5), None],
        ]) {
            r.corners = c.to_vec();
        }
        // The corner the lap slid most in, by its name.
        s.rows[1].slid_most = Some((1, 9.0));
        assert!(
            sheet_text(&s).contains("| slid lock front 1 rear 0 spin 12 m most T2 9 | pit"),
            "{}",
            sheet_text(&s)
        );
        assert!(
            sheet_text(&s).ends_with(
                "ideal by corner 1:29.500\n\
                 corners (exit to exit) T1 T2\n\
                 lap 2 corners 10.000 20.000\n\
                 lap 3 corners 11.000 21.000\n\
                 lap 4 corners 10.500 --\n\
                 best corners 10.000 20.000\n\
                 mean loss 0.250 0.000\n"
            ),
            "{}",
            sheet_text(&s)
        );
    }
}
