//! Channels worked out from other channels: `throttle_pct - brake_pct`,
//! `abs(steer_deg) * speed_kmh`, `d(speed_kmh) / 3.6 / 9.81` (longitudinal
//! G from the speed).
//!
//! A small language on purpose: numbers, channel names, `+ - * /`,
//! brackets and a few functions. The studio and `vr lab --math` take the
//! same text, so an engineer and an agent define a channel the same way.

use crate::lap::LapData;

/// An expression over a lap's channels.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Num(f64),
    Channel(String),
    Neg(Box<Expr>),
    Op(char, Box<Expr>, Box<Expr>),
    Call(Func, Vec<Expr>),
}

/// The functions an expression can call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Func {
    Abs,
    Sqrt,
    Min,
    Max,
    /// The angle of the vector `(x, y)` from the x axis, degrees:
    /// `angle(vel_y_mps, vel_x_mps)` is the car's slip angle.
    Angle,
    /// Change per second.
    D,
    /// The mean over a window of so many seconds around each row: takes
    /// the noise out of a channel, and out of its change per second.
    Smooth,
}

impl Func {
    fn of(name: &str) -> Option<(Func, usize)> {
        Some(match name {
            "abs" => (Func::Abs, 1),
            "sqrt" => (Func::Sqrt, 1),
            "min" => (Func::Min, 2),
            "max" => (Func::Max, 2),
            "angle" => (Func::Angle, 2),
            "d" => (Func::D, 1),
            "smooth" => (Func::Smooth, 2),
            _ => return None,
        })
    }
}

/// A named channel and its expression: `name = expr`.
#[derive(Debug, Clone, PartialEq)]
pub struct Definition {
    pub name: String,
    pub expr: Expr,
    /// As written, `name = expr`, to show and to keep.
    pub text: String,
}

/// The file in the sessions folder that keeps the definitions made in the
/// studio or with `vr lab math --add`: one `name = expr` a line, `#` for
/// a note. Plain text, so a person can edit it and an agent can read it.
pub const FILE: &str = "math.txt";

/// The definitions kept in `dir`; none when there is no file. A line that
/// does not read is told with its number.
pub fn load(dir: &std::path::Path) -> Result<Vec<Definition>, String> {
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
        .map(|(i, l)| definition(l).map_err(|e| format!("{FILE}:{}: {e}", i + 1)))
        .collect()
}

/// Keeps `defs` in `dir`, in order.
pub fn save(dir: &std::path::Path, defs: &[Definition]) -> std::io::Result<()> {
    let mut out = String::from("# vr のチャンネルの式。1 行に `名前 = 式`。\n");
    for d in defs {
        out.push_str(&d.text);
        out.push('\n');
    }
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join(FILE), out)
}

/// The kept definitions with `given` after them; one given under a kept
/// name takes its place.
pub fn merge(kept: Vec<Definition>, given: &[Definition]) -> Vec<Definition> {
    kept.into_iter()
        .filter(|k| !given.iter().any(|g| g.name == k.name))
        .chain(given.iter().cloned())
        .collect()
}

/// Reads `name = expr`.
pub fn definition(text: &str) -> Result<Definition, String> {
    let (name, expr) = text
        .split_once('=')
        .ok_or_else(|| format!("expected NAME = EXPRESSION: {text}"))?;
    let name = name.trim();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(format!("a name is letters, digits and _: {name:?}"));
    }
    Ok(Definition {
        name: name.to_string(),
        text: format!("{name} = {}", expr.trim()),
        expr: parse(expr)?,
    })
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Num(f64),
    Name(String),
    Sym(char),
}

fn tokens(text: &str) -> Result<Vec<Token>, String> {
    let mut out = Vec::new();
    // What is left to read; each token takes its length off the front, so
    // the reading always moves on.
    let mut rest = text.trim_start();
    while let Some(c) = rest.chars().next() {
        // At least the first character, which `keep` takes.
        let run =
            |keep: fn(char) -> bool| rest.find(|c: char| !keep(c)).unwrap_or(rest.len()).max(1);
        let (token, len) = if c.is_ascii_digit() || c == '.' {
            let len = run(|c| c.is_ascii_digit() || c == '.');
            let word = &rest[..len];
            let n = word.parse().map_err(|_| format!("not a number: {word}"))?;
            (Token::Num(n), len)
        } else if c.is_ascii_alphabetic() || c == '_' {
            let len = run(|c| c.is_ascii_alphanumeric() || c == '_');
            (Token::Name(rest[..len].to_string()), len)
        } else if "+-*/(),".contains(c) {
            (Token::Sym(c), 1)
        } else {
            return Err(format!("unexpected {c:?}"));
        };
        out.push(token);
        let tail = &rest[len..];
        rest = tail.trim_start();
    }
    Ok(out)
}

struct Parser {
    tokens: Vec<Token>,
    at: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(&Token::Sym(c)) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    /// `term (+|- term)*`
    fn sum(&mut self) -> Result<Expr, String> {
        let mut e = self.product()?;
        loop {
            let op = if self.eat('+') {
                '+'
            } else if self.eat('-') {
                '-'
            } else {
                return Ok(e);
            };
            e = Expr::Op(op, Box::new(e), Box::new(self.product()?));
        }
    }

    /// `unary (*|/ unary)*`
    fn product(&mut self) -> Result<Expr, String> {
        let mut e = self.unary()?;
        loop {
            let op = if self.eat('*') {
                '*'
            } else if self.eat('/') {
                '/'
            } else {
                return Ok(e);
            };
            e = Expr::Op(op, Box::new(e), Box::new(self.unary()?));
        }
    }

    fn unary(&mut self) -> Result<Expr, String> {
        if self.eat('-') {
            return Ok(Expr::Neg(Box::new(self.unary()?)));
        }
        self.atom()
    }

    fn atom(&mut self) -> Result<Expr, String> {
        let t = self.peek().cloned().ok_or("the expression ends too soon")?;
        self.at += 1;
        match t {
            Token::Num(v) => Ok(Expr::Num(v)),
            Token::Sym('(') => {
                let e = self.sum()?;
                if !self.eat(')') {
                    return Err("a ( is not closed".into());
                }
                Ok(e)
            }
            Token::Name(n) if self.eat('(') => {
                let (f, arity) = Func::of(&n).ok_or_else(|| format!("no function {n}"))?;
                let mut args = vec![self.sum()?];
                while self.eat(',') {
                    args.push(self.sum()?);
                }
                if !self.eat(')') {
                    return Err(format!("{n}( is not closed"));
                }
                if args.len() != arity {
                    return Err(format!("{n} takes {arity}, not {}", args.len()));
                }
                Ok(Expr::Call(f, args))
            }
            Token::Name(n) => Ok(Expr::Channel(n)),
            Token::Sym(c) => Err(format!("unexpected {c:?}")),
        }
    }
}

/// Reads an expression.
pub fn parse(text: &str) -> Result<Expr, String> {
    let mut p = Parser {
        tokens: tokens(text)?,
        at: 0,
    };
    let e = p.sum()?;
    match p.peek() {
        None => Ok(e),
        Some(t) => Err(format!("unexpected {t:?} after the expression")),
    }
}

impl Expr {
    /// The channels it reads, each once, in the order they appear.
    pub fn channels(&self) -> Vec<String> {
        let mut out = Vec::new();
        self.walk(&mut |e| {
            if let Expr::Channel(c) = e
                && !out.contains(c)
            {
                out.push(c.clone());
            }
        });
        out
    }

    fn walk(&self, f: &mut impl FnMut(&Expr)) {
        f(self);
        match self {
            Expr::Num(_) | Expr::Channel(_) => {}
            Expr::Neg(e) => e.walk(f),
            Expr::Op(_, a, b) => {
                a.walk(f);
                b.walk(f);
            }
            Expr::Call(_, args) => args.iter().for_each(|a| a.walk(f)),
        }
    }

    /// Its value at each row of the lap; unknown where a channel is.
    pub fn eval(&self, lap: &LapData) -> Result<Vec<f64>, String> {
        let n = lap.len();
        Ok(match self {
            Expr::Num(v) => vec![*v; n],
            Expr::Channel(c) => lap
                .channel(c)
                .ok_or_else(|| format!("the lap has no {c}"))?
                .to_vec(),
            Expr::Neg(e) => e.eval(lap)?.into_iter().map(|v| -v).collect(),
            Expr::Op(op, a, b) => {
                let (a, b) = (a.eval(lap)?, b.eval(lap)?);
                a.iter()
                    .zip(&b)
                    .map(|(x, y)| match op {
                        '+' => x + y,
                        '-' => x - y,
                        '*' => x * y,
                        _ => {
                            if *y == 0.0 {
                                f64::NAN
                            } else {
                                x / y
                            }
                        }
                    })
                    .collect()
            }
            Expr::Call(f, args) => {
                let a = args[0].eval(lap)?;
                match f {
                    Func::Abs => a.iter().map(|v| v.abs()).collect(),
                    Func::Sqrt => a.iter().map(|v| v.sqrt()).collect(),
                    Func::Min | Func::Max => {
                        let b = args[1].eval(lap)?;
                        a.iter()
                            .zip(&b)
                            .map(|(x, y)| {
                                if *f == Func::Min {
                                    x.min(*y)
                                } else {
                                    x.max(*y)
                                }
                            })
                            .collect()
                    }
                    Func::Angle => {
                        let b = args[1].eval(lap)?;
                        a.iter()
                            .zip(&b)
                            .map(|(y, x)| y.atan2(*x).to_degrees())
                            .collect()
                    }
                    Func::D => per_second(&a, &lap.time),
                    Func::Smooth => {
                        let window = args[1].eval(lap)?.first().copied().unwrap_or(0.0);
                        smooth(&a, &lap.time, window)
                    }
                }
            }
        })
    }
}

/// The change of `v` per second: the slope between the rows either side.
fn per_second(v: &[f64], time: &[f64]) -> Vec<f64> {
    let n = v.len().min(time.len());
    (0..n)
        .map(|i| {
            let (a, b) = (i.saturating_sub(1), (i + 1).min(n - 1));
            let dt = time[b] - time[a];
            if dt > 0.0 {
                (v[b] - v[a]) / dt
            } else {
                f64::NAN
            }
        })
        .collect()
}

/// The mean of the known values within `seconds / 2` of each row, by
/// time; none known gives NaN. No window leaves `v` as it is.
fn smooth(v: &[f64], time: &[f64], seconds: f64) -> Vec<f64> {
    let n = v.len().min(time.len());
    if seconds.is_nan() || seconds <= 0.0 {
        return v[..n].to_vec();
    }
    let half = seconds / 2.0;
    let time = &time[..n];
    // Running sums of the finite values and their count, so each window is
    // two lookups: rows [lo, hi) are the ones within half a window.
    let mut sums = vec![(0.0, 0usize)];
    for x in &v[..n] {
        let (sum, count) = sums[sums.len() - 1];
        sums.push(if x.is_finite() {
            (sum + x, count + 1)
        } else {
            (sum, count)
        });
    }
    time.iter()
        .map(|t| {
            let lo = time.partition_point(|s| *s < t - half);
            let hi = time.partition_point(|s| *s <= t + half);
            let count = sums[hi].1 - sums[lo].1;
            if count == 0 {
                f64::NAN
            } else {
                (sums[hi].0 - sums[lo].0) / count as f64
            }
        })
        .collect()
}

/// Adds the channel `def` defines to the lap.
pub fn add(lap: &mut LapData, def: &Definition) -> Result<(), String> {
    let v = def.expr.eval(lap)?;
    lap.channels.insert(def.name.clone(), v);
    Ok(())
}

/// Reads definitions; the first mistake is told with its text.
pub fn definitions(texts: &[String]) -> Result<Vec<Definition>, String> {
    texts
        .iter()
        .map(|t| definition(t).map_err(|e| format!("{t}: {e}")))
        .collect()
}

/// The channels to read from the lap for `keys` when some of them, or what
/// they are made of, are defined by `defs`.
pub fn needs(keys: &[&str], defs: &[Definition]) -> Vec<String> {
    let defined = |k: &str| defs.iter().any(|d| d.name == k);
    let mut out: Vec<String> = Vec::new();
    let wanted = keys
        .iter()
        .map(|k| k.to_string())
        .chain(defs.iter().flat_map(|d| d.expr.channels()));
    for k in wanted {
        if !defined(&k) && !out.contains(&k) {
            out.push(k);
        }
    }
    out
}

/// The definitions `keys` use, directly or through another, in order. Only
/// these are computed: one that cannot be for a lap fails only what uses it.
pub fn reached(keys: &[&str], defs: &[Definition]) -> Vec<Definition> {
    let mut want: Vec<String> = keys.iter().map(|k| k.to_string()).collect();
    let mut used = vec![false; defs.len()];
    for (i, d) in defs.iter().enumerate().rev() {
        if want.contains(&d.name) {
            used[i] = true;
            want.extend(d.expr.channels());
        }
    }
    defs.iter()
        .zip(used)
        .filter(|&(_, u)| u)
        .map(|(d, _)| d.clone())
        .collect()
}

/// Adds the channels `defs` define, in order: a definition may use the
/// ones before it.
pub fn apply(lap: &mut LapData, defs: &[Definition]) -> Result<(), String> {
    defs.iter().try_for_each(|d| add(lap, d))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::lap::Source;

    fn lap() -> LapData {
        LapData {
            session: "s".into(),
            lap: 1,
            time_s: Some(3.0),
            length_m: 30.0,
            source: Source::Lake,
            distance: vec![0.0, 10.0, 20.0, 30.0],
            time: vec![0.0, 1.0, 2.0, 3.0],
            channels: BTreeMap::from([
                ("speed_kmh".into(), vec![36.0, 72.0, 108.0, 108.0]),
                ("throttle_pct".into(), vec![100.0, 50.0, 0.0, f64::NAN]),
                ("brake_pct".into(), vec![0.0, 10.0, 80.0, 0.0]),
            ]),
            x: Vec::new(),
            y: Vec::new(),
        }
    }

    #[test]
    fn only_the_definitions_asked_for_are_computed() {
        let defs = definitions(&[
            "mps = speed_kmh / 3.6".into(),
            "broken = no_such_channel * 2".into(),
            "kms = mps / 1000".into(),
            "pressed = brake_pct / 100".into(),
        ])
        .unwrap();
        let names = |keys: &[&str]| -> Vec<String> {
            reached(keys, &defs).into_iter().map(|d| d.name).collect()
        };
        assert_eq!(names(&["kms"]), ["mps", "kms"]);
        assert_eq!(names(&["speed_kmh", "pressed"]), ["pressed"]);
        assert!(names(&["speed_kmh"]).is_empty());
        let mut l = lap();
        assert!(apply(&mut l, &defs).is_err());
        let mut l = lap();
        apply(&mut l, &reached(&["kms"], &defs)).unwrap();
        assert_eq!(l.channel("kms").unwrap()[0], 0.01);
    }

    fn eval(text: &str) -> Vec<f64> {
        parse(text).unwrap().eval(&lap()).unwrap()
    }

    #[test]
    fn products_bind_before_sums_and_brackets_first() {
        assert_eq!(eval("1 + 2 * 3"), [7.0; 4]);
        assert_eq!(eval("(1 + 2) * 3"), [9.0; 4]);
        assert_eq!(eval("8 / 2 / 2"), [2.0; 4]);
        assert_eq!(eval("8 - 2 - 2"), [4.0; 4]);
        assert_eq!(eval("-2 * -3"), [6.0; 4]);
        assert_eq!(eval("-(1 + 2) + 1"), [-2.0; 4]);
        assert_eq!(eval("1.5"), [1.5; 4]);
    }

    #[test]
    fn channels_are_read_row_by_row() {
        assert_eq!(eval("throttle_pct - brake_pct")[..3], [100.0, 40.0, -80.0]);
        assert!(eval("throttle_pct - brake_pct")[3].is_nan());
        assert_eq!(eval("speed_kmh / 3.6"), [10.0, 20.0, 30.0, 30.0]);
        assert_eq!(eval("distance + time"), [0.0, 11.0, 22.0, 33.0]);
        let div = eval("1 / brake_pct");
        assert!(div[0].is_nan(), "nothing for a division by zero");
        assert_eq!(div[1], 0.1);
    }

    #[test]
    fn functions_take_their_number_of_arguments() {
        assert_eq!(eval("abs(0 - brake_pct)"), [0.0, 10.0, 80.0, 0.0]);
        assert_eq!(eval("sqrt(brake_pct * 10)")[3], 0.0);
        assert_eq!(eval("sqrt(brake_pct * 10)")[2], (800.0f64).sqrt());
        assert_eq!(eval("min(brake_pct, 20)"), [0.0, 10.0, 20.0, 0.0]);
        assert_eq!(eval("max(brake_pct, 20)"), [20.0, 20.0, 80.0, 20.0]);
        // 36 km/h more each second: 10 m/s².
        assert_eq!(eval("d(speed_kmh) / 3.6"), [10.0, 10.0, 5.0, 0.0]);
        assert_eq!(parse("min(1)").unwrap_err(), "min takes 2, not 1");
        assert_eq!(parse("abs(1, 2)").unwrap_err(), "abs takes 1, not 2");
        assert_eq!(parse("cos(1)").unwrap_err(), "no function cos");
    }

    #[test]
    fn an_angle_is_in_degrees_from_the_second_to_the_first() {
        let mut l = lap();
        l.channels
            .insert("vel_y_mps".into(), vec![0.0, 1.0, -1.0, f64::NAN]);
        l.channels
            .insert("vel_x_mps".into(), vec![10.0, 1.0, 1.0, 1.0]);
        let v = parse("angle(vel_y_mps, vel_x_mps)")
            .unwrap()
            .eval(&l)
            .unwrap();
        assert_eq!(&v[..3], &[0.0, 45.0, -45.0]);
        assert!(v[3].is_nan());
        assert!(parse("angle(vel_y_mps)").is_err());
    }

    #[test]
    fn smoothing_takes_the_mean_of_the_window_around_each_row() {
        let t = [0.0, 1.0, 2.0, 3.0, 4.0];
        let v = [0.0, 10.0, 20.0, 30.0, f64::NAN];
        assert_eq!(smooth(&v, &t, 2.0), [5.0, 10.0, 20.0, 25.0, 30.0]);
        // Just under a row away: it stays out.
        assert_eq!(smooth(&v[..4], &t[..4], 1.98), v[..4]);
        assert!(smooth(&[f64::NAN], &[0.0], 1.0)[0].is_nan());
        assert_eq!(smooth(&v[..2], &t, 0.0), [0.0, 10.0]);
        assert_eq!(smooth(&v[..2], &t, -1.0), [0.0, 10.0]);
        assert_eq!(smooth(&v[..2], &t, f64::NAN), [0.0, 10.0]);
        assert!(smooth(&[], &[], 1.0).is_empty());
        // In an expression, the window is a number of seconds.
        assert_eq!(eval("smooth(brake_pct, 0)"), eval("brake_pct"));
        assert_eq!(parse("smooth(1)").unwrap_err(), "smooth takes 2, not 1");
    }

    #[test]
    fn a_change_needs_time_to_pass() {
        assert!(per_second(&[0.0, 5.0], &[1.0, 1.0])[0].is_nan());
        assert_eq!(
            per_second(&[0.0, 5.0, 7.0], &[0.0, 1.0, 3.0]),
            [5.0, 7.0 / 3.0, 1.0]
        );
        assert!(per_second(&[], &[]).is_empty());
    }

    #[test]
    fn mistakes_are_told() {
        assert_eq!(parse("1 +").unwrap_err(), "the expression ends too soon");
        assert_eq!(parse("(1 + 2").unwrap_err(), "a ( is not closed");
        assert_eq!(parse("abs(1").unwrap_err(), "abs( is not closed");
        assert_eq!(
            parse("1 2").unwrap_err(),
            "unexpected Num(2.0) after the expression"
        );
        assert_eq!(parse("1 $ 2").unwrap_err(), "unexpected '$'");
        assert_eq!(parse(")").unwrap_err(), "unexpected ')'");
        assert_eq!(parse("1..2").unwrap_err(), "not a number: 1..2");
        assert_eq!(
            parse("nope * 2").unwrap().eval(&lap()).unwrap_err(),
            "the lap has no nope"
        );
    }

    #[test]
    fn a_definition_names_a_new_channel() {
        let d = definition(" pedals = throttle_pct - brake_pct ").unwrap();
        assert_eq!(d.name, "pedals");
        assert_eq!(d.text, "pedals = throttle_pct - brake_pct");
        assert_eq!(d.expr.channels(), ["throttle_pct", "brake_pct"]);
        let mut l = lap();
        add(&mut l, &d).unwrap();
        assert_eq!(l.channels["pedals"][1], 40.0);
        assert_eq!(
            definition("x").unwrap_err(),
            "expected NAME = EXPRESSION: x"
        );
        assert_eq!(
            definition("a b = 1").unwrap_err(),
            "a name is letters, digits and _: \"a b\""
        );
        assert!(definition(" = 1").is_err());
        assert_eq!(
            parse("abs(speed_kmh - speed_kmh) + min(brake_pct, -speed_kmh)")
                .unwrap()
                .channels(),
            ["speed_kmh", "brake_pct"]
        );
    }

    #[test]
    fn definitions_read_what_they_are_made_of_and_build_on_each_other() {
        let defs = definitions(&[
            "mps = speed_kmh / 3.6".to_string(),
            "half = mps / 2".to_string(),
        ])
        .unwrap();
        assert_eq!(
            needs(&["half", "brake_pct", "speed_kmh"], &defs),
            ["brake_pct", "speed_kmh"]
        );
        let mut l = lap();
        apply(&mut l, &defs).unwrap();
        assert_eq!(l.channels["half"], [5.0, 10.0, 15.0, 15.0]);
        assert_eq!(
            definitions(&["bad".to_string()]).unwrap_err(),
            "bad: expected NAME = EXPRESSION: bad"
        );
        let wrong = definitions(&["x = nope".to_string()]).unwrap();
        assert_eq!(apply(&mut l, &wrong).unwrap_err(), "the lap has no nope");
    }

    #[test]
    fn definitions_are_kept_in_the_sessions_folder() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("sessions");
        assert_eq!(load(&sub).unwrap(), []);
        let defs = definitions(&["a = 1".to_string(), "b = a*2".to_string()]).unwrap();
        save(&sub, &defs).unwrap();
        let text = std::fs::read_to_string(sub.join(FILE)).unwrap();
        assert_eq!(
            text,
            "# vr のチャンネルの式。1 行に `名前 = 式`。\na = 1\nb = a*2\n"
        );
        assert_eq!(load(&sub).unwrap(), defs);
        std::fs::write(sub.join(FILE), "# note\n\n  \na = 1\nbad\n").unwrap();
        assert_eq!(
            load(&sub).unwrap_err(),
            "math.txt:5: expected NAME = EXPRESSION: bad"
        );
        std::fs::remove_file(sub.join(FILE)).unwrap();
        std::fs::create_dir(sub.join(FILE)).unwrap();
        assert!(load(&sub).unwrap_err().starts_with("math.txt: "));
    }

    #[test]
    fn a_given_definition_takes_the_place_of_a_kept_one() {
        let kept = definitions(&["a = 1".to_string(), "b = 2".to_string()]).unwrap();
        let given = definitions(&["a = 3".to_string(), "c = 4".to_string()]).unwrap();
        let names: Vec<String> = merge(kept, &given).into_iter().map(|d| d.text).collect();
        assert_eq!(names, ["b = 2", "a = 3", "c = 4"]);
    }
}
