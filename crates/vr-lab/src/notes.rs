//! What the driver said about a run, at a place on a lap: "loose on entry
//! at T3". Kept a session a file, a note a line, so the studio, `vr lab
//! notes` and an agent read and write the same notes and lay them beside
//! the data.

use serde::Serialize;
use std::path::{Path, PathBuf};

/// What a note is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Tag {
    Under,
    Over,
    Traction,
    Brake,
    Other,
}

impl Tag {
    pub const ALL: [Tag; 5] = [Tag::Under, Tag::Over, Tag::Traction, Tag::Brake, Tag::Other];

    /// The word kept in the file and given on the command line.
    pub fn key(self) -> &'static str {
        match self {
            Tag::Under => "under",
            Tag::Over => "over",
            Tag::Traction => "traction",
            Tag::Brake => "brake",
            Tag::Other => "other",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Tag::Under => "アンダー",
            Tag::Over => "オーバー",
            Tag::Traction => "トラクション",
            Tag::Brake => "ブレーキ",
            Tag::Other => "その他",
        }
    }

    /// From its key or its label.
    pub fn parse(s: &str) -> Option<Tag> {
        Tag::ALL
            .into_iter()
            .find(|t| t.key() == s || t.label() == s)
    }
}

/// One thing the driver said, where on which lap.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Note {
    pub lap: i32,
    /// Metres from the line.
    pub at_m: f64,
    pub tag: Tag,
    pub text: String,
}

impl Note {
    /// The line kept in the file: lap, metres, tag and text, tab apart.
    pub fn line(&self) -> String {
        let text = self.text.replace(['\t', '\n', '\r'], " ");
        format!(
            "{}\t{:.0}\t{}\t{}",
            self.lap,
            self.at_m,
            self.tag.key(),
            text.trim()
        )
    }

    /// A line of the file, or as typed: `3 1234 under loose on entry`
    /// (tabs or spaces; the text is the rest).
    pub fn parse(line: &str) -> Result<Note, String> {
        let mut parts = line.trim().splitn(4, char::is_whitespace);
        let mut next = |what: &str| {
            parts
                .next()
                .filter(|p| !p.is_empty())
                .ok_or_else(|| format!("{what}がありません: {line}"))
        };
        let lap = next("周")?;
        let lap: i32 = lap
            .trim_start_matches(['L', 'l'])
            .parse()
            .map_err(|_| format!("周が数ではありません: {lap}"))?;
        let at = next("距離")?;
        let at_m: f64 = at
            .trim_end_matches('m')
            .parse()
            .map_err(|_| format!("距離が数ではありません: {at}"))?;
        let tag = next("種類")?;
        let tag = Tag::parse(tag).ok_or_else(|| {
            let keys: Vec<&str> = Tag::ALL.iter().map(|t| t.key()).collect();
            format!("種類は {} のどれか: {tag}", keys.join("/"))
        })?;
        let text = parts.next().unwrap_or("").trim().to_string();
        Ok(Note {
            lap,
            at_m,
            tag,
            text,
        })
    }

    /// As told to a person: "L3 1234 m アンダー 入口で逃げる".
    pub fn told(&self) -> String {
        self.told_in(None)
    }

    /// With the corner it was said in: "L3 1234 m（T3）アンダー …".
    pub fn told_in(&self, corner: Option<&str>) -> String {
        let at = match corner {
            Some(c) => format!("{:.0} m（{c}）", self.at_m),
            None => format!("{:.0} m ", self.at_m),
        };
        let head = format!("L{} {at}{}", self.lap, self.tag.label());
        if self.text.is_empty() {
            head
        } else {
            format!("{head} {}", self.text)
        }
    }
}

const DIR: &str = "notes";

fn file(dir: &Path, session: &str) -> PathBuf {
    let name: String = session
        .chars()
        .map(|c| {
            // `_` stands in for the rest anyway.
            if c.is_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    dir.join(DIR).join(format!("{name}.tsv"))
}

/// The notes of a session in the store at `dir`, in lap and track order;
/// none when nothing was said.
pub fn load(dir: &Path, session: &str) -> Result<Vec<Note>, String> {
    let path = file(dir, session);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let mut notes = text
        .lines()
        .enumerate()
        .filter(|(_, l)| {
            let l = l.trim();
            !l.is_empty() && !l.starts_with('#')
        })
        .map(|(i, l)| Note::parse(l).map_err(|e| format!("{}:{}: {e}", path.display(), i + 1)))
        .collect::<Result<Vec<_>, _>>()?;
    sort(&mut notes);
    Ok(notes)
}

/// Keeps `notes` as the session's, in lap and track order; with none,
/// the file goes.
pub fn save(dir: &Path, session: &str, notes: &[Note]) -> std::io::Result<()> {
    let path = file(dir, session);
    if notes.is_empty() {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let mut notes = notes.to_vec();
    sort(&mut notes);
    let mut out = String::from(
        "# ドライバーのメモ。1 行に 周 距離(m) 種類 文。種類は under/over/traction/brake/other\n",
    );
    for n in &notes {
        out.push_str(&n.line());
        out.push('\n');
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, out)
}

/// Lap by lap, along each lap.
pub fn sort(notes: &mut [Note]) {
    notes.sort_by(|a, b| a.lap.cmp(&b.lap).then(a.at_m.total_cmp(&b.at_m)));
}

/// Metres either side of the apex that are the apex, not the way in or
/// out.
pub const APEX_M: f64 = 25.0;

/// Where in a corner a place is, against its apex (the lowest speed):
/// 進入, 旋回中 or 立ち上がり, as drivers tell balance (not 頂点: the
/// line's apex is where it turns most, not where it is slowest). The way out starts
/// where the throttle goes on past the apex (`throttle_on`), as a driver
/// feels it, however long the slow part; [`APEX_M`] past the apex where
/// the throttle is not known.
pub fn phase(at: f64, apex: f64, throttle_on: Option<f64>) -> &'static str {
    let out = throttle_on.filter(|on| *on > apex).unwrap_or(apex + APEX_M);
    if at < apex - APEX_M {
        "進入"
    } else if at > out {
        "立ち上がり"
    } else {
        "旋回中"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(lap: i32, at_m: f64, tag: Tag, text: &str) -> Note {
        Note {
            lap,
            at_m,
            tag,
            text: text.into(),
        }
    }

    #[test]
    fn a_tag_reads_by_its_key_or_its_label() {
        for t in Tag::ALL {
            assert_eq!(Tag::parse(t.key()), Some(t));
            assert_eq!(Tag::parse(t.label()), Some(t));
        }
        assert_eq!(Tag::parse("アンダー"), Some(Tag::Under));
        assert_eq!(Tag::parse("traction"), Some(Tag::Traction));
        assert_eq!(Tag::parse("loose"), None);
        let keys: Vec<&str> = Tag::ALL.iter().map(|t| t.key()).collect();
        assert_eq!(keys, ["under", "over", "traction", "brake", "other"]);
        let labels: Vec<&str> = Tag::ALL.iter().map(|t| t.label()).collect();
        assert_eq!(
            labels,
            ["アンダー", "オーバー", "トラクション", "ブレーキ", "その他"]
        );
    }

    #[test]
    fn a_note_is_a_line_and_back() {
        let n = note(3, 1234.4, Tag::Over, "入口で\tリアが出る\n");
        assert_eq!(n.line(), "3\t1234\tover\t入口で リアが出る");
        assert_eq!(
            Note::parse(&n.line()),
            Ok(note(3, 1234.0, Tag::Over, "入口で リアが出る"))
        );
        // As typed: spaces, an L before the lap, m after the metres, the
        // tag in Japanese, words with spaces.
        assert_eq!(
            Note::parse(" L12 800m アンダー  mid corner push "),
            Ok(note(12, 800.0, Tag::Under, "mid corner push"))
        );
        assert_eq!(Note::parse("4 10 brake"), Ok(note(4, 10.0, Tag::Brake, "")));
        assert_eq!(
            Note::parse("4 10"),
            Err("種類がありません: 4 10".to_string())
        );
        assert_eq!(Note::parse(""), Err("周がありません: ".to_string()));
        assert_eq!(
            Note::parse("x 10 brake"),
            Err("周が数ではありません: x".to_string())
        );
        assert_eq!(Note::parse("4"), Err("距離がありません: 4".to_string()));
        assert_eq!(
            Note::parse("4 far brake"),
            Err("距離が数ではありません: far".to_string())
        );
        assert_eq!(
            Note::parse("4 10 loose"),
            Err("種類は under/over/traction/brake/other のどれか: loose".to_string())
        );
    }

    #[test]
    fn a_note_tells_its_lap_place_and_kind() {
        assert_eq!(
            note(3, 1234.4, Tag::Under, "入口で逃げる").told(),
            "L3 1234 m アンダー 入口で逃げる"
        );
        assert_eq!(note(3, 10.0, Tag::Other, "").told(), "L3 10 m その他");
        assert_eq!(
            note(3, 1234.4, Tag::Under, "入口で逃げる").told_in(Some("T3")),
            "L3 1234 m（T3）アンダー 入口で逃げる"
        );
    }

    #[test]
    fn a_place_in_a_corner_is_told_against_its_apex() {
        assert_eq!(phase(74.0, 100.0, None), "進入");
        assert_eq!(phase(75.0, 100.0, None), "旋回中");
        assert_eq!(phase(125.0, 100.0, None), "旋回中");
        assert_eq!(phase(126.0, 100.0, None), "立ち上がり");
        // A long slow part: the apex until the throttle goes on.
        assert_eq!(phase(160.0, 100.0, Some(160.0)), "旋回中");
        assert_eq!(phase(161.0, 100.0, Some(160.0)), "立ち上がり");
        assert_eq!(phase(74.0, 100.0, Some(160.0)), "進入");
        // On early: from there.
        assert_eq!(phase(111.0, 100.0, Some(110.0)), "立ち上がり");
        // On before the apex (never off): the apex's own span.
        assert_eq!(phase(125.0, 100.0, Some(100.0)), "旋回中");
        assert_eq!(phase(126.0, 100.0, Some(90.0)), "立ち上がり");
    }

    #[test]
    fn the_notes_of_a_session_are_kept_in_order() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path(), "s/1"), Ok(Vec::new()));
        let notes = [
            note(4, 50.0, Tag::Brake, "b"),
            note(3, 900.0, Tag::Over, "a2"),
            note(3, 100.0, Tag::Under, "a1"),
        ];
        save(dir.path(), "s/1", &notes).unwrap();
        // One file a session, its name safe for any session id.
        assert!(dir.path().join("notes/s_1.tsv").exists());
        let read = load(dir.path(), "s/1").unwrap();
        let texts: Vec<&str> = read.iter().map(|n| n.text.as_str()).collect();
        assert_eq!(texts, ["a1", "a2", "b"]);
        assert_eq!(load(dir.path(), "other"), Ok(Vec::new()));
        // A line written by hand that does not read: where it is.
        let path = dir.path().join("notes/s_1.tsv");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("# "));
        std::fs::write(&path, format!("{text}\n3 x under\n")).unwrap();
        let err = load(dir.path(), "s/1").unwrap_err();
        assert!(
            err.ends_with("s_1.tsv:6: 距離が数ではありません: x"),
            "{err}"
        );
        // None left: the file goes; again, nothing to do.
        save(dir.path(), "s/1", &[]).unwrap();
        assert!(!path.exists());
        save(dir.path(), "s/1", &[]).unwrap();
        // A folder where the file should be: neither read nor taken away.
        std::fs::create_dir_all(&path).unwrap();
        assert!(load(dir.path(), "s/1").unwrap_err().contains("s_1.tsv"));
        assert!(save(dir.path(), "s/1", &[]).is_err());
    }
}
