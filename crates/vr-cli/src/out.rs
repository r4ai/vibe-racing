//! Writing answers: whole, or only the values `--select` names.

use std::sync::OnceLock;

use serde::Serialize;

static SELECT: OnceLock<Option<String>> = OnceLock::new();

/// The values to keep of every JSON answer of this run.
pub fn set_select(path: Option<String>) {
    let _ = SELECT.set(path.filter(|p| !p.trim().is_empty()));
}

fn selection() -> Option<&'static str> {
    SELECT.get().and_then(|s| s.as_deref())
}

/// An answer as one line of JSON, or the values selected: text and numbers
/// bare, the rest as JSON.
pub fn render<T: Serialize + ?Sized>(v: &T) -> anyhow::Result<String> {
    Ok(match selection() {
        Some(path) => {
            let v = serde_json::to_value(v)?;
            vr_engine::select::to_line(&vr_engine::select::select(&v, path)?)
        }
        None => serde_json::to_string(v)?,
    })
}

/// Prints an answer as JSON (or the values selected).
pub fn json<T: Serialize + ?Sized>(v: &T) -> anyhow::Result<()> {
    println!("{}", render(v)?);
    Ok(())
}
