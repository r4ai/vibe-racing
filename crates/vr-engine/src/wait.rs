//! Waiting for a moment: an event of some kinds, or a live value past a
//! threshold (`vr wait`). The caller feeds what it reads, as often as it
//! likes; [`Wait::check`] says whether the moment has come.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::{Event, EventsReport, LiveReport, Meta};

/// How a live value is compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Op {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
}

impl Op {
    fn as_str(self) -> &'static str {
        match self {
            Op::Lt => "<",
            Op::Le => "<=",
            Op::Gt => ">",
            Op::Ge => ">=",
            Op::Eq => "=",
            Op::Ne => "!=",
        }
    }

    fn holds(self, a: f64, b: f64) -> bool {
        match self {
            Op::Lt => a < b,
            Op::Le => a <= b,
            Op::Gt => a > b,
            Op::Ge => a >= b,
            Op::Eq => a == b,
            Op::Ne => a != b,
        }
    }
}

/// A live value against a number, e.g. `fuel<3` or `lap >= 12`.
#[derive(Debug, Clone, PartialEq)]
pub struct Condition {
    pub key: String,
    pub op: Op,
    pub value: f64,
}

impl Condition {
    /// Whether it holds now; `None` while the value is not known.
    pub fn holds(&self, values: &BTreeMap<String, f64>) -> Option<bool> {
        values.get(&self.key).map(|v| self.op.holds(*v, self.value))
    }
}

impl fmt::Display for Condition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}{}", self.key, self.op.as_str(), self.value)
    }
}

impl FromStr for Condition {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        // Two-character operators first: `<=` is not `<` then `=3`.
        const OPS: [(&str, Op); 7] = [
            ("<=", Op::Le),
            (">=", Op::Ge),
            ("!=", Op::Ne),
            ("==", Op::Eq),
            ("<", Op::Lt),
            (">", Op::Gt),
            ("=", Op::Eq),
        ];
        let (at, sym, op) = OPS
            .iter()
            .filter_map(|(sym, op)| s.find(sym).map(|at| (at, *sym, *op)))
            .min_by_key(|(at, sym, _)| (*at, std::cmp::Reverse(sym.len())))
            .ok_or_else(|| format!("`{s}`: no comparison (<, <=, >, >=, =, !=)"))?;
        let key = s[..at].trim();
        let number = s[at + sym.len()..].trim();
        if key.is_empty() {
            return Err(format!("`{s}`: no value name before `{sym}`"));
        }
        // A name `vr live` never gives would wait out the whole time.
        if !crate::live::LIVE_KEYS.iter().any(|(name, _)| *name == key) {
            return Err(format!("`{s}`: no live value {key} (`vr live` lists them)"));
        }
        let value: f64 = number
            .parse()
            .map_err(|_| format!("`{s}`: `{number}` is not a number"))?;
        if !value.is_finite() {
            return Err(format!("`{s}`: `{number}` is not a finite number"));
        }
        Ok(Condition {
            key: key.to_string(),
            op,
            value,
        })
    }
}

/// What ended the wait.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum Hit {
    /// An event of one of the kinds asked for.
    Event { event: Event },
    /// A live value past its threshold.
    Value {
        condition: String,
        key: String,
        value: f64,
    },
}

/// The answer of `vr wait`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WaitReport {
    pub meta: Meta,
    /// What came; `None` when the time ran out.
    pub hit: Option<Hit>,
    pub timed_out: bool,
    pub waited_s: f64,
}

/// Wait for any of: an event of the given kinds (`EventKind` names, as in
/// `type` of `vr events -f json`), or a condition holding.
#[derive(Debug, Clone, Default)]
pub struct Wait {
    kinds: Vec<String>,
    until: Vec<Condition>,
    /// Events up to this one were there before the wait.
    seen: Option<u64>,
}

impl Wait {
    pub fn new(kinds: Vec<String>, until: Vec<Condition>) -> Self {
        Self {
            kinds,
            until,
            seen: None,
        }
    }

    /// Nothing to wait for.
    pub fn is_empty(&self) -> bool {
        self.kinds.is_empty() && self.until.is_empty()
    }

    /// The events to ask for next: those after the last seen.
    pub fn since(&self) -> Option<u64> {
        self.seen
    }

    /// Whether the moment has come. Events from before the first check
    /// do not count; a condition that already holds does.
    pub fn check(&mut self, events: &EventsReport, live: &LiveReport) -> Option<Hit> {
        let first = self.seen.is_none();
        let after = self.seen.unwrap_or(events.last_seq);
        self.seen = Some(events.last_seq.max(after));
        if !first
            && let Some(e) = events
                .events
                .iter()
                .filter(|e| e.seq > after)
                .find(|e| self.kinds.iter().any(|k| *k == kind_name(e)))
        {
            return Some(Hit::Event { event: e.clone() });
        }
        self.until.iter().find_map(|c| {
            c.holds(&live.values)?.then(|| Hit::Value {
                condition: c.to_string(),
                key: c.key.clone(),
                value: live.values[&c.key],
            })
        })
    }
}

/// The event's kind as JSON names it (`pit_stop_done`, `flag`...).
pub fn kind_name(e: &Event) -> String {
    serde_json::to_value(&e.kind)
        .ok()
        .and_then(|v| v.get("type")?.as_str().map(str::to_string))
        .unwrap_or_default()
}

impl WaitReport {
    /// One line: what came, or that the time ran out.
    pub fn to_text(&self) -> String {
        match &self.hit {
            Some(Hit::Event { event }) => format!("{}\n", crate::render::event_to_text(event)),
            Some(Hit::Value {
                condition,
                key,
                value,
            }) => format!("{condition}: {key}={value}\n"),
            None => format!("timed out after {:.0} s\n", self.waited_s),
        }
    }
}
