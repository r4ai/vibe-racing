//! The answers of `vr lab` as compact text, tuned for agents answering
//! on the radio; `-f json` gives the same as one object.

use super::*;

pub(super) fn opt(v: Option<f64>, places: usize) -> String {
    v.map_or("--".into(), |v| num(v, places))
}

/// The run sheet as text: a line per lap, then the best and the ideal.
pub(super) fn sheet_text(s: &vr_lab::Sheet) -> String {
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
            "lap {} {} {} | S {} | top {} min {} | full {} brake {} coast {} | fuel {} | tyres {}{}{}\n",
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
            // Metres the fronts and rears locked and the rears spun.
            r.slides_m.map_or(String::new(), |m| format!(
                " | slid lock front {} rear {} spin {} m{}",
                num(m[0], 0),
                num(m[1], 0),
                num(m[2], 0),
                // The corner it slid most in.
                r.slid_most
                    .and_then(|(k, m)| Some((s.corner_names.get(k)?, m)))
                    .map_or(String::new(), |(n, m)| format!(" most {n} {}", num(m, 0)))
            )),
            if flags.is_empty() {
                String::new()
            } else {
                format!(" | {}", flags.join(" "))
            }
        ));
    }
    for st in &s.stops {
        out.push_str(&format!(
            "stop in L{} | lost {} | lane {} | standing {} | fuel {}\n",
            st.in_lap,
            st.lost_s.map_or("--".into(), |t| format!("{t:.1} s")),
            st.lane_s.map_or("--".into(), |t| format!("{t:.1} s")),
            st.still_s.map_or("--".into(), |t| format!("{t:.1} s")),
            st.fuel_l.map_or("--".into(), |f| format!("+{f:.1} L")),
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
    // A named track: each lap's corners, each from the exit before.
    if !s.corner_names.is_empty() {
        let line = |v: &[Option<f64>]| v.iter().map(|v| opt(*v, 3)).collect::<Vec<_>>().join(" ");
        out.push_str(&format!(
            "corners (exit to exit) {}\n",
            s.corner_names.join(" ")
        ));
        for r in &s.rows {
            out.push_str(&format!("lap {} corners {}\n", r.lap, line(&r.corners)));
        }
        out.push_str(&format!("best corners {}\n", line(&s.best_corners)));
        out.push_str(&format!(
            "mean loss {}\n",
            line(&vr_lab::sheet::corner_losses(s))
        ));
    }
    out
}

/// Runs side by side: the sessions, then a line a figure, each run's
/// value in order. Two runs: a time's change from the second (the older)
/// to the first is told, or said to be inside the laps' spread.
pub(super) fn outings_text(ids: &[String], lines: &[vr_lab::outing::Line]) -> String {
    let mut out = format!("runs {}\n", ids.join(" | "));
    for l in lines {
        let values: Vec<String> = l.values.iter().map(|v| opt(*v, l.places)).collect();
        let unit = if l.unit.is_empty() {
            String::new()
        } else {
            format!(" {}", l.unit)
        };
        let verdict = match l.values.len() {
            2 => l
                .verdict(1, 0)
                .filter(|_| l.diff(0, 1).is_some_and(|d| d != 0.0))
                .map_or(String::new(), |v| format!("（{}）", v.label())),
            _ => String::new(),
        };
        out.push_str(&format!(
            "{}{unit}: {}{verdict}\n",
            l.label,
            values.join(" | ")
        ));
    }
    out
}

/// The notes numbered as `--remove` takes them, a line each.
pub(super) fn notes_text(notes: &[vr_lab::notes::Note]) -> String {
    if notes.is_empty() {
        return "no notes\n".into();
    }
    notes
        .iter()
        .enumerate()
        .map(|(k, n)| format!("{} {}\n", k + 1, n.told()))
        .collect()
}

/// The pace against another car, then a lap a line: mine, theirs and
/// the difference, `·` where either is no pace.
pub(super) fn rival_text(v: &vr_lab::race::Rival) -> String {
    let mut out = format!("{}\n", v.told());
    for l in &v.laps {
        let t = |t: Option<f64>| t.map_or("--".into(), fmt_lap);
        let d = l
            .mine_s
            .zip(l.theirs_s)
            .map_or("--".into(), |(m, t)| vr_lab::targets::signed(m - t));
        let mark = if l.counted { "" } else { " ·" };
        out.push_str(&format!(
            "L{} {} {} {d}{mark}\n",
            l.lap,
            t(l.mine_s),
            t(l.theirs_s)
        ));
    }
    out
}

/// A corner a line: the laps read, then each figure as mean ±σ (best:
/// its value on the lap fastest through the corner).
pub(super) fn spread_text(spreads: &[vr_lab::report::CornerSpread]) -> String {
    let mut out = String::new();
    for c in spreads {
        let one = |name: &str, s: Option<vr_lab::report::Spread>, digits: usize, unit: &str| {
            s.map_or(format!("{name} --"), |s| {
                let best = s
                    .best
                    .map_or(String::new(), |b| format!(" (best {b:.digits$})"));
                format!("{name} {:.digits$} ±{:.digits$} {unit}{best}", s.mean, s.sd)
            })
        };
        let best = c.best_lap.map_or("--".into(), |l| format!("L{l}"));
        out.push_str(&format!(
            "{} | {} laps, fastest {best} | {} | {} | {} | {}\n",
            c.corner,
            c.laps,
            one("brake on", c.brake_on_m, 0, "m"),
            one("min", c.min_kmh, 1, "km/h"),
            one("pickup", c.pickup_m, 0, "m"),
            one("time", c.time_s, 3, "s"),
        ));
    }
    out
}

/// The targets set after a session, numbered; then how those set after
/// the run before went, a line each.
pub(super) fn targets_text(
    targets: &[String],
    before: Option<&str>,
    follow_ups: &[vr_lab::targets::FollowUp],
) -> String {
    let mut out = if targets.is_empty() {
        "no targets\n".to_string()
    } else {
        targets
            .iter()
            .enumerate()
            .map(|(k, t)| format!("{} {t}\n", k + 1))
            .collect()
    };
    if let (Some(b), false) = (before, follow_ups.is_empty()) {
        out.push_str(&format!("set after {b}:\n"));
        for f in follow_ups {
            out.push_str(&format!("- {}\n", f.told()));
        }
    }
    out
}

pub(super) fn columns_text(columns: &[vr_lab::report::Values]) -> String {
    columns
        .iter()
        .map(|c| {
            let laps: Vec<String> = c
                .laps
                .iter()
                .map(|(l, v)| format!("{l} {}", opt(*v, 2)))
                .collect();
            format!("{} ({}): {}\n", c.label, c.unit, laps.join(" · "))
        })
        .collect()
}

/// The exit report as lines: each exit with each lap's loss and where it
/// went, and the reference's throttle.
pub(super) fn exits_text(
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

/// The pace report: each lap with its fuel and its time at the last lap's
/// fuel, the lines through them, then the notes.
pub(super) fn pace_text(p: &vr_lab::pace::Pace) -> String {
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

/// The platform report: ride heights and rake by speed band, the floor,
/// the dampers, then the changes.
pub(super) fn platform_text(
    p: &vr_lab::platform::Platform,
    changes: &[vr_lab::platform::Change],
) -> String {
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
pub(super) fn tyres_text(
    laps: &[vr_lab::tyres::LapTyres],
    changes: &[vr_lab::tyres::Change],
) -> String {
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
pub(super) fn lines_text(
    lines: &[vr_lab::line::CornerLine],
    advice: &[Vec<Option<String>>],
) -> String {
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
pub(super) fn balance_text(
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
    let named = b.laps.iter().map(|l| (format!("lap {}", l.lap), l));
    for (name, l) in named.chain([("all laps".to_string(), &b.all)]) {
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
pub(super) fn brake_text(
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

pub(super) fn corners_text(c: &vr_lab::track::Corners) -> String {
    let how = match (&c.file, c.read_off) {
        (Some(f), _) => format!(
            "read off {}, kept in {}",
            c.read_from.as_ref().map_or("the laps".into(), |r| format!(
                "L{} of {}",
                r.lap, r.session
            )),
            f.display()
        ),
        (None, true) => "read off the laps".to_string(),
        (None, false) => "written in the program".to_string(),
    };
    let mut out = format!(
        "{} ({:.0} m): {} corners, {how}\n",
        c.track,
        c.length_m,
        c.corners.len()
    );
    for k in &c.corners {
        out += &format!("{}\t{:.0}–{:.0} m\n", k.name, k.from_m, k.to_m);
    }
    out
}
