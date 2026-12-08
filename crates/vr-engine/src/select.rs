//! Picking values out of any answer: `ahead.gap_s`, `rows[0].car.number`,
//! `frame.cars[number=23].extra.tyre_compound`, `laps[*].time_s`,
//! `laps[-1]`. Several paths separated by commas give one object.

use serde_json::{Map, Value};

/// One step of a path.
#[derive(Debug, Clone, PartialEq)]
enum Step {
    Key(String),
    /// From the end when negative.
    Index(i64),
    All,
    /// Elements whose `key` (a dotted path) reads as `value`.
    Filter(Vec<String>, String),
}

/// What a path does not say right.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("bad path `{path}`: {why}")]
pub struct PathError {
    pub path: String,
    pub why: String,
}

fn parse(path: &str) -> Result<Vec<Step>, PathError> {
    let bad = |why: &str| PathError {
        path: path.to_string(),
        why: why.to_string(),
    };
    let mut steps = Vec::new();
    let mut rest = path.trim();
    // `.x` and `$.x` read as `x`.
    rest = rest.strip_prefix('$').unwrap_or(rest);
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix('.') {
            rest = r;
            continue;
        }
        if let Some(r) = rest.strip_prefix('[') {
            let end = r.find(']').ok_or_else(|| bad("a `[` is not closed"))?;
            let inside = r[..end].trim();
            rest = &r[end + 1..];
            steps.push(if inside == "*" || inside.is_empty() {
                Step::All
            } else if let Some((k, v)) = inside.split_once('=') {
                let key: Vec<String> = k
                    .trim()
                    .split('.')
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect();
                if key.is_empty() {
                    return Err(bad("a filter needs a key: [number=23]"));
                }
                Step::Filter(key, v.trim().trim_matches(['"', '\'']).to_string())
            } else {
                Step::Index(
                    inside
                        .parse()
                        .map_err(|_| bad("inside [] goes a number, * or key=value"))?,
                )
            });
            continue;
        }
        let end = rest.find(['.', '[']).unwrap_or(rest.len());
        let key = &rest[..end];
        steps.push(if key == "*" {
            Step::All
        } else {
            Step::Key(key.to_string())
        });
        rest = &rest[end..];
    }
    Ok(steps)
}

/// A value as a filter compares it: text as it is, anything else as JSON.
fn as_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn at<'a>(v: &'a Value, key: &[String]) -> Option<&'a Value> {
    key.iter().try_fold(v, |v, k| v.get(k))
}

fn eval(v: &Value, steps: &[Step]) -> Value {
    let Some((step, rest)) = steps.split_first() else {
        return v.clone();
    };
    match step {
        Step::Key(k) => match v {
            Value::Object(m) => m.get(k).map_or(Value::Null, |x| eval(x, rest)),
            // A key after `[*]` reaches into every element.
            Value::Array(a) => Value::Array(a.iter().map(|x| eval(x, steps)).collect()),
            _ => Value::Null,
        },
        Step::Index(i) => {
            let Value::Array(a) = v else {
                return Value::Null;
            };
            let i = if *i < 0 { a.len() as i64 + i } else { *i };
            usize::try_from(i)
                .ok()
                .and_then(|i| a.get(i))
                .map_or(Value::Null, |x| eval(x, rest))
        }
        Step::All => match v {
            Value::Array(a) => Value::Array(a.iter().map(|x| eval(x, rest)).collect()),
            Value::Object(m) => Value::Array(m.values().map(|x| eval(x, rest)).collect()),
            _ => Value::Null,
        },
        Step::Filter(key, want) => {
            let Value::Array(a) = v else {
                return Value::Null;
            };
            let hits: Vec<&Value> = a
                .iter()
                .filter(|x| at(x, key).is_some_and(|k| as_text(k) == *want))
                .collect();
            // One car asked for by its number is that car, not a list of one.
            match hits.as_slice() {
                [one] => eval(one, rest),
                _ => Value::Array(hits.into_iter().map(|x| eval(x, rest)).collect()),
            }
        }
    }
}

/// The value at `path`, or an object of `path: value` for several paths
/// separated by commas. Missing values are null.
pub fn select(v: &Value, path: &str) -> Result<Value, PathError> {
    let paths = split_paths(path);
    if paths.is_empty() {
        return Ok(v.clone());
    }
    if paths.len() == 1 {
        return Ok(eval(v, &parse(paths[0])?));
    }
    let mut out = Map::new();
    for p in paths {
        out.insert(p.trim().to_string(), eval(v, &parse(p)?));
    }
    Ok(Value::Object(out))
}

/// Commas outside brackets separate paths.
fn split_paths(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut start) = (0i32, 0);
    for (i, c) in s.char_indices() {
        match c {
            '[' => depth += 1,
            // A stray `]` closes nothing: the paths after it still part.
            ']' => depth = (depth - 1).max(0),
            ',' if depth == 0 => {
                out.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out.into_iter().filter(|p| !p.trim().is_empty()).collect()
}

/// A selected value as one line of text: text and numbers bare, the rest JSON.
pub fn to_line(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "null".to_string(),
        other => other.to_string(),
    }
}

/// Every path in a value, with what is there, for finding what to select.
pub fn paths(v: &Value) -> Vec<(String, String)> {
    fn walk(v: &Value, at: String, out: &mut Vec<(String, String)>) {
        match v {
            Value::Object(m) => {
                for (k, x) in m {
                    let p = if at.is_empty() {
                        k.clone()
                    } else {
                        format!("{at}.{k}")
                    };
                    walk(x, p, out);
                }
            }
            // Lists show their first element only: `[0]` stands for each.
            Value::Array(a) => match a.first() {
                Some(x) => walk(x, format!("{at}[0]"), out),
                None => out.push((at, "[]".to_string())),
            },
            other => out.push((at, other.to_string())),
        }
    }
    let mut out = Vec::new();
    walk(v, String::new(), &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn commas_inside_brackets_do_not_part_paths() {
        assert_eq!(split_paths("a[x=1,2].b,c"), ["a[x=1,2].b", "c"]);
        assert_eq!(split_paths("a[b[0],c],d"), ["a[b[0],c]", "d"]);
        // A stray closing bracket closes nothing.
        assert_eq!(split_paths("a],b,c"), ["a]", "b", "c"]);
        assert_eq!(split_paths("a]],b[0],c"), ["a]]", "b[0]", "c"]);
        assert_eq!(split_paths("a, ,b"), ["a", "b"]);
        // The first and the last element.
        let v = json!({"rows": [1, 2, 3]});
        assert_eq!(select(&v, "rows[0]").unwrap(), json!(1));
        assert_eq!(select(&v, "rows[-1]").unwrap(), json!(3));
        assert_eq!(select(&v, "rows[-3]").unwrap(), json!(1));
    }

    fn doc() -> Value {
        json!({
            "ahead": {"gap_s": 1.25, "car": {"number": "7"}},
            "rows": [
                {"car": {"number": "1", "driver": "A"}, "laps": 10},
                {"car": {"number": "23", "driver": "B"}, "laps": 9},
                {"car": {"number": "5", "driver": "C"}, "laps": 9}
            ],
            "n": 3
        })
    }

    #[test]
    fn keys_indexes_and_the_end() {
        let d = doc();
        assert_eq!(select(&d, "ahead.gap_s").unwrap(), json!(1.25));
        assert_eq!(select(&d, "$.ahead.car.number").unwrap(), json!("7"));
        assert_eq!(select(&d, ".n").unwrap(), json!(3));
        assert_eq!(select(&d, "rows[1].car.driver").unwrap(), json!("B"));
        assert_eq!(select(&d, "rows[-1].car.number").unwrap(), json!("5"));
        assert_eq!(select(&d, "rows[-3].laps").unwrap(), json!(10));
        assert_eq!(select(&d, "rows[3]").unwrap(), Value::Null);
        assert_eq!(select(&d, "rows[-4]").unwrap(), Value::Null);
        assert_eq!(select(&d, "nothing.here").unwrap(), Value::Null);
        assert_eq!(select(&d, "n.deeper").unwrap(), Value::Null);
        assert_eq!(select(&d, "n[0]").unwrap(), Value::Null);
        assert_eq!(select(&d, "").unwrap(), d);
    }

    #[test]
    fn every_element_and_filters() {
        let d = doc();
        assert_eq!(
            select(&d, "rows[*].car.number").unwrap(),
            json!(["1", "23", "5"])
        );
        assert_eq!(
            select(&d, "rows.car.driver").unwrap(),
            json!(["A", "B", "C"])
        );
        assert_eq!(select(&d, "rows[].laps").unwrap(), json!([10, 9, 9]));
        assert_eq!(select(&d, "ahead.*").unwrap().as_array().unwrap().len(), 2);
        assert_eq!(select(&d, "n[*]").unwrap(), Value::Null);
        // One hit is the element itself; numbers compare as written.
        assert_eq!(
            select(&d, "rows[car.number=23].car.driver").unwrap(),
            json!("B")
        );
        assert_eq!(select(&d, "rows[car.number='23'].laps").unwrap(), json!(9));
        assert_eq!(
            select(&d, "rows[laps=9].car.number").unwrap(),
            json!(["23", "5"])
        );
        assert_eq!(select(&d, "rows[laps=8]").unwrap(), json!([]));
        assert_eq!(select(&d, "ahead[laps=8]").unwrap(), Value::Null);
    }

    #[test]
    fn several_paths_make_one_object() {
        let d = doc();
        assert_eq!(
            select(&d, "ahead.gap_s, rows[car.number=5].car.driver").unwrap(),
            json!({"ahead.gap_s": 1.25, "rows[car.number=5].car.driver": "C"})
        );
        assert_eq!(select(&d, "n,").unwrap(), json!(3));
    }

    #[test]
    fn bad_paths_say_why() {
        let d = doc();
        assert!(select(&d, "rows[0").unwrap_err().why.contains("not closed"));
        assert!(select(&d, "rows[x]").unwrap_err().why.contains("number"));
        assert!(select(&d, "rows[=1]").unwrap_err().why.contains("key"));
        assert_eq!(
            select(&d, "rows[0").unwrap_err().to_string(),
            "bad path `rows[0`: a `[` is not closed"
        );
    }

    #[test]
    fn lines_and_paths() {
        assert_eq!(to_line(&json!("x")), "x");
        assert_eq!(to_line(&json!(1.5)), "1.5");
        assert_eq!(to_line(&Value::Null), "null");
        assert_eq!(to_line(&json!([1, 2])), "[1,2]");
        let mut p = paths(&json!({"a": {"b": 1}, "l": [{"x": true}], "e": []}));
        // Key order depends on serde_json's `preserve_order`, set elsewhere.
        p.sort();
        assert_eq!(
            p,
            vec![
                ("a.b".to_string(), "1".to_string()),
                ("e".to_string(), "[]".to_string()),
                ("l[0].x".to_string(), "true".to_string()),
            ]
        );
    }
}
