//! `vr lab`: analysis of kept sessions, the same numbers the studio shows.

use std::process::ExitCode;

use anyhow::{Context, bail};
use clap::Subcommand;
use vr_engine::render::fmt_lap;
use vr_lab::{compare, lap, library, stats};
use vr_server::{FindError, SessionStore, sessions_dir};

use crate::{EXIT_NOT_FOUND, Format};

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
    let need = vr_lab::math::needs(keys, defs);
    let need: Vec<&str> = need.iter().map(String::as_str).collect();
    let mut l = load(store, s, &lap::Want::only(&need))?;
    vr_lab::math::apply(&mut l, defs).map_err(anyhow::Error::msg)?;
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
            let laps = lap::laps(store, &r.id)?;
            let lake = vr_server::lake::folder(store.dir(), &r.id)
                .join("telemetry")
                .is_dir();
            #[derive(serde::Serialize)]
            struct Line {
                lap: i32,
                time_s: Option<f64>,
                pit: bool,
                source: lap::Source,
            }
            let traced: Vec<i32> = store.traces(&r.id).iter().map(|t| t.lap).collect();
            let lines: Vec<Line> = laps
                .iter()
                .map(|&n| {
                    let rec = r.laps.iter().find(|l| l.lap == n);
                    Line {
                        lap: n,
                        time_s: rec.and_then(|l| l.time_s),
                        pit: rec.is_some_and(|l| l.pit),
                        source: if lake || !traced.contains(&n) {
                            lap::Source::Lake
                        } else {
                            lap::Source::Trace
                        },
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
        LabCmd::Sheet { session } => {
            let sheet = vr_lab::sheet::sheet(store, &session)?;
            match fmt {
                Format::Json => crate::out::json(&sheet)?,
                Format::Text => print!("{}", sheet_text(&sheet)),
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
            let o = compare::overlay(&data, 1.0);
            if o.grid.is_empty() {
                bail!("the laps have no distance in common");
            }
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
            let o = compare::overlay(&data, 1.0);
            if o.grid.is_empty() {
                bail!("the laps have no distance in common");
            }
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
            let o = compare::overlay(&data, 1.0);
            if o.grid.is_empty() {
                bail!("the laps have no distance in common");
            }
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
            let o = compare::overlay(&data, 1.0);
            if o.grid.is_empty() {
                bail!("the laps have no distance in common");
            }
            let segs = compare::segments(record.track.as_deref(), reference.length_m);
            let zones = vr_lab::brake::zones(&o, &segs, 0);
            let bias = record
                .setup
                .as_ref()
                .and_then(|s| vr_lab::brake::setup_bias(&vr_lab::race::setup_rows(s, None)));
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
            let o = compare::overlay(&data, 1.0);
            if o.grid.is_empty() {
                bail!("the laps have no distance in common");
            }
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
                                    "{:+.3}s min {}{}{}",
                                    l.delta_s,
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
                        .map(|d| format!("{d:+.3}s"))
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
    }
    Ok(())
}

fn opt(v: Option<f64>, places: usize) -> String {
    v.map_or("--".into(), |v| num(v, places))
}

/// The run sheet as text: a line per lap, then the best and the ideal.
fn sheet_text(s: &vr_lab::Sheet) -> String {
    let mut out = format!(
        "{}{}\n",
        s.session,
        if s.game_sectors {
            " | game sectors"
        } else {
            ""
        }
    );
    for r in &s.rows {
        let sectors: Vec<String> = r.sectors.iter().map(|v| opt(*v, 3)).collect();
        let mut flags = Vec::new();
        if r.first {
            flags.push("first");
        }
        if r.pit {
            flags.push("pit");
        }
        if r.invalid {
            flags.push("invalid");
        }
        if r.caution {
            flags.push("caution");
        }
        let share = |v: Option<f64>| v.map_or("--".into(), |v| format!("{:.1}%", v * 100.0));
        out.push_str(&format!(
            "lap {} {} {} | S {} | top {} min {} | full {} brake {} coast {} | fuel {} | tyres {}{}\n",
            r.lap,
            r.time_s.map_or("--".into(), fmt_lap),
            r.gap_s.map_or("--".into(), |g| format!("{g:+.3}")),
            sectors.join(" "),
            opt(r.top_kmh, 0),
            opt(r.min_kmh, 0),
            share(r.full_throttle),
            share(r.braking),
            share(r.coasting),
            opt(r.fuel_l, 2),
            r.tyres_c.map_or("--".into(), |t| t
                .iter()
                .map(|v| num(*v, 0))
                .collect::<Vec<_>>()
                .join("/")),
            if flags.is_empty() {
                String::new()
            } else {
                format!(" | {}", flags.join(" "))
            }
        ));
    }
    let best: Vec<String> = s.best_sectors.iter().map(|v| opt(*v, 3)).collect();
    out.push_str(&format!(
        "best {} | best sectors {} | ideal {} | ideal by corner {}\n",
        s.best_s.map_or("--".into(), fmt_lap),
        best.join(" "),
        s.ideal_s.map_or("--".into(), fmt_lap),
        s.ideal_by_corner_s.map_or("--".into(), fmt_lap)
    ));
    out
}

/// The exit report as lines: each exit with each lap's loss and where it
/// went, and the reference's throttle.
fn exits_text(
    exits: &[vr_lab::exit::Exit],
    advice: &[Vec<Option<vr_lab::brake::Advice>>],
) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for (k, e) in exits.iter().enumerate() {
        let full =
            e.laps[0]
                .shape
                .as_ref()
                .map_or(String::new(), |s| match (s.full_m, s.to_full_s) {
                    (Some(m), Some(t)) => {
                        format!(": on {:.0} m, full {m:.0} m in {t:.2}s", s.pickup_m)
                    }
                    _ => format!(": on {:.0} m, never full", s.pickup_m),
                });
        let _ = writeln!(
            out,
            "{} exit ({:.0}-{:.0} m){full}",
            e.corner, e.from_m, e.to_m
        );
        for (i, l) in e.laps.iter().enumerate().skip(1) {
            let why = advice
                .get(i)
                .and_then(|a| a.get(k)?.as_ref())
                .map_or(String::new(), |a| format!(" {}: {}", a.phase, a.said));
            let _ = writeln!(out, "  lap {} {:+.3}s{why}", l.lap, l.total_s);
        }
    }
    out
}

/// The platform report: ride heights and rake by speed band, the floor,
/// the dampers, then the changes.
fn pace_text(p: &vr_lab::pace::Pace) -> String {
    use std::fmt::Write;
    let mut out = format!(
        "lap time / fuel over the last (kg) / at the last lap's fuel ({:.3} s a kg)\n",
        p.sec_per_kg
    );
    for l in &p.laps {
        let _ = writeln!(
            out,
            "  lap {} {} / {} / {}",
            l.lap,
            fmt_lap(l.time_s),
            l.fuel_kg.map_or("--".into(), |k| format!("{k:.1}")),
            l.corrected_s.map_or("--".into(), fmt_lap)
        );
    }
    let spread: Vec<String> = p
        .sector_spread_s
        .iter()
        .map(|s| s.map_or("--".into(), |s| format!("{s:.3}")))
        .collect();
    let _ = writeln!(
        out,
        "a lap: raw {:+.3} s, fuel out {} | spread {:.3} s, sectors {}",
        p.raw_slope_s,
        p.fade_s.map_or("--".into(), |f| format!("{f:+.3} s")),
        p.spread_s,
        spread.join(" / ")
    );
    for n in vr_lab::pace::notes(p) {
        let _ = writeln!(out, "{n}");
    }
    out
}

fn platform_text(p: &vr_lab::platform::Platform, changes: &[vr_lab::platform::Change]) -> String {
    use std::fmt::Write;
    use vr_lab::lap::{SPEED_BANDS, WHEELS};
    let mut out = String::from("ride (front / rear / rake mm)\n");
    for (b, h) in SPEED_BANDS.iter().zip(&p.bands) {
        let said = h.map_or("--".to_string(), |h| {
            format!("{:.1} / {:.1} / {:.1}", h.front_mm, h.rear_mm, h.rake_mm())
        });
        let _ = writeln!(out, "  {} {said}", b.0);
    }
    let _ = writeln!(
        out,
        "dampers (fast rebound / rebound / bump / fast bump %), floor"
    );
    for (k, (_, name)) in WHEELS.iter().enumerate() {
        let d = p.dampers[k].map_or("--".to_string(), |d| {
            d.share.map(|s| format!("{:.0}", s * 100.0)).join(" / ")
        });
        let floor = p.bottom_m[k].map_or("--".to_string(), |m| format!("{m:.0} m"));
        let low = p.lowest_mm[k].map_or("--".to_string(), |m| format!("{m:.1} mm"));
        let _ = writeln!(out, "  {name} {d}, on the ground {floor}, lowest {low}");
    }
    for c in changes {
        let _ = writeln!(out, "{}: {} -> {}", c.at, c.symptom, c.change);
    }
    out
}

/// The tyre report: each lap's tyres as outer/middle/inner °C, pressure
/// and wear, then the changes over all the laps.
fn tyres_text(laps: &[vr_lab::tyres::LapTyres], changes: &[vr_lab::tyres::Change]) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for l in laps {
        let _ = writeln!(out, "lap {} (outer/middle/inner °C, kPa, worn %)", l.lap);
        for ((_, name), t) in vr_lab::lap::WHEELS.iter().zip(&l.tyres) {
            let said = t.map_or("--".to_string(), |t| {
                format!(
                    "{:.1} / {:.1} / {:.1}, {}, {}",
                    t.outer_c,
                    t.middle_c,
                    t.inner_c,
                    t.pressure_kpa
                        .map_or("--".to_string(), |p| format!("{p:.1}")),
                    t.worn_pct.map_or("--".to_string(), |w| format!("{w:.2}"))
                )
            });
            let _ = writeln!(out, "  {name} {said}");
        }
    }
    for c in changes {
        let _ = writeln!(out, "{}: {} -> {}", c.at, c.symptom, c.change);
    }
    out
}

/// The line report: each corner with the reference's turn-in, apex and
/// radius, then each lap against it and what to do.
fn lines_text(lines: &[vr_lab::line::CornerLine], advice: &[Vec<Option<String>>]) -> String {
    use std::fmt::Write;
    let m = |v: Option<f64>| v.map_or("--".to_string(), |v| format!("{v:.0} m"));
    let by = |a: Option<f64>, b: Option<f64>| {
        a.zip(b)
            .map_or("--".to_string(), |(a, b)| format!("{:+.0}", a - b))
    };
    let mut out = String::new();
    for (k, c) in lines.iter().enumerate() {
        let r = &c.laps[0];
        let _ = writeln!(
            out,
            "{} ({:.0}-{:.0} m, {}): turn-in {}, apex {}, radius {}",
            c.corner,
            c.from_m,
            c.to_m,
            if c.turn > 0.0 { "left" } else { "right" },
            m(r.turn_in_m),
            m(r.apex_m),
            m(r.radius_m)
        );
        for (i, l) in c.laps.iter().enumerate().skip(1) {
            let inside = l
                .inside_m
                .iter()
                .map(|v| v.map_or("--".to_string(), |v| format!("{v:+.1}")))
                .collect::<Vec<_>>()
                .join(" / ");
            let why = advice
                .get(i)
                .and_then(|a| a.get(k)?.as_ref())
                .map_or(String::new(), |a| format!(": {a}"));
            let _ = writeln!(
                out,
                "  lap {} turn-in {}, apex {}, radius {}, inside {inside} m{why}",
                l.lap,
                by(l.turn_in_m, r.turn_in_m),
                by(l.apex_m, r.apex_m),
                m(l.radius_m)
            );
        }
    }
    out
}

/// The balance report as lines: the fit, each lap's table of understeer
/// by part and speed, the setup, then each corner's differences.
fn balance_text(
    b: &vr_lab::balance::Balance,
    shifts: &[Vec<(usize, bool)>],
    advice: &[Vec<Option<(&'static str, String)>>],
) -> String {
    use std::fmt::Write;
    use vr_lab::balance::PHASES;
    use vr_lab::lap::SPEED_BANDS as BANDS;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "steering gain {:.1}, understeer gradient {:.1} deg/G",
        b.fit.gain, b.fit.gradient
    );
    let cell = |c: &Option<vr_lab::balance::Cell>| {
        c.map_or("      -".to_string(), |c| format!("{:>7.1}", c.per_g))
    };
    for l in b.laps.iter().chain([&b.all]) {
        let name = if l.lap == 0 {
            "all laps".to_string()
        } else {
            format!("lap {}", l.lap)
        };
        let _ = writeln!(
            out,
            "{name} (deg/G){}",
            BANDS
                .iter()
                .map(|b| format!(" {:>5}", b.0))
                .collect::<String>()
        );
        for (p, row) in l.cells.iter().enumerate() {
            let _ = writeln!(
                out,
                "  {:<6}{}",
                PHASES[p],
                row.iter().map(cell).collect::<String>()
            );
        }
    }
    for s in &b.setup {
        let _ = writeln!(out, "setup: {} -> {} ({})", s.symptom, s.change, s.why);
    }
    for (i, each) in shifts.iter().enumerate() {
        for &(p, more) in each {
            let said = vr_lab::balance::shift_text(p, more);
            let _ = writeln!(out, "lap {}: {said}", b.laps[i].lap);
        }
    }
    for (k, c) in b.corners.iter().enumerate() {
        let deg = |v: &Option<f64>| v.map_or("-".to_string(), |v| format!("{v:.1}"));
        let r = &c.laps[0];
        let _ = writeln!(
            out,
            "{} ({:.0}-{:.0} m): {} / {} / {}",
            c.corner,
            c.from_m,
            c.to_m,
            deg(&r[0]),
            deg(&r[1]),
            deg(&r[2])
        );
        for (i, said) in advice.iter().enumerate().skip(1) {
            if let Some((part, said)) = said.get(k).and_then(Option::as_ref) {
                let _ = writeln!(out, "  lap {} {part}: {said}", b.laps[i].lap);
            }
        }
    }
    out
}

/// The brake report as lines: each stop with each lap's loss and where it
/// went, then the bias the session's stops ask for.
fn brake_text(
    zones: &[vr_lab::brake::Zone],
    advice: &[&Vec<(String, Option<vr_lab::brake::Advice>)>],
    bias: Option<&vr_lab::brake::BiasTrial>,
) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for (z, zone) in zones.iter().enumerate() {
        let _ = writeln!(
            out,
            "{} ({:.0}-{:.0} m)",
            zone.corner, zone.from_m, zone.to_m
        );
        for (i, l) in zone.laps.iter().enumerate().skip(1) {
            let why = advice
                .get(i)
                .and_then(|a| a.get(z)?.1.as_ref())
                .map_or(String::new(), |a| format!(" {}: {}", a.phase, a.said));
            let _ = writeln!(out, "  lap {} {:+.3}s{why}", l.lap, l.total_s);
        }
    }
    if let Some(b) = bias {
        let to = b
            .suggest
            .map_or("no change".to_string(), |s| format!("-> {:.1}%", s * 100.0));
        let gain = b
            .gain_s
            .map_or(String::new(), |g| format!(", up to {:+.3}s a lap", -g));
        let _ = writeln!(
            out,
            "bias {:.1}% ({}) {to}: front first in {}, rear first in {} of {} stops; locked {:.0}/{:.0} m{gain}, {:?}",
            b.now * 100.0,
            b.now_from,
            b.front_first,
            b.rear_first,
            b.stops,
            b.front_lock_m,
            b.rear_lock_m,
            b.certainty
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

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
            top_kmh: Some(251.4),
            min_kmh: Some(78.6),
            full_throttle: Some(0.555),
            braking: Some(0.124),
            coasting: Some(0.0456),
            fuel_l: Some(2.512),
            tyres_c: Some([88.4, 90.0, 80.2, 81.0]),
            pit,
            invalid: lap == 3,
            caution: lap == 3,
            first: lap == 2,
            clean: !pit,
        };
        let mut bare = row(4, None, false);
        bare.top_kmh = None;
        bare.tyres_c = None;
        bare.full_throttle = None;
        bare.braking = None;
        bare.coasting = None;
        let mut s = vr_lab::Sheet {
            session: "s".into(),
            rows: vec![row(2, Some(90.0), false), row(3, Some(91.25), true), bare],
            best_s: Some(90.0),
            sector_starts: vr_lab::sheet::THIRDS.to_vec(),
            game_sectors: false,
            best_sectors: vec![Some(30.0), Some(29.5), Some(30.5)],
            ideal_s: Some(90.0),
            ideal_by_corner_s: Some(89.5),
        };
        assert_eq!(
            sheet_text(&s),
            "s\n\
             lap 2 1:30.000 +0.000 | S 30.000 29.500 30.500 | top 251 min 79 | full 55.5% brake 12.4% coast 4.6% | fuel 2.51 | tyres 88/90/80/81 | first\n\
             lap 3 1:31.250 +1.250 | S 30.000 29.500 31.750 | top 251 min 79 | full 55.5% brake 12.4% coast 4.6% | fuel 2.51 | tyres 88/90/80/81 | pit invalid caution\n\
             lap 4 -- -- | S 30.000 29.500 -- | top -- min 79 | full -- brake -- coast -- | fuel 2.51 | tyres --\n\
             best 1:30.000 | best sectors 30.000 29.500 30.500 | ideal 1:30.000 | ideal by corner 1:29.500\n"
        );
        s.game_sectors = true;
        assert!(sheet_text(&s).starts_with("s | game sectors\nlap 2 "));
    }
}
