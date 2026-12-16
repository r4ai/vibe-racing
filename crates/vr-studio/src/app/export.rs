//! The screen as a picture: what is shown, saved as a PNG beside the
//! sessions, to send or keep with the setup sheet.

use std::path::{Path, PathBuf};

use iced::window::Screenshot;

/// The folder the pictures go to, under the sessions'.
pub const DIR: &str = "exports";

/// The name of a picture of `tab` of `session` taken at `stamp`.
pub fn name(session: &str, tab: &str, stamp: &str) -> String {
    named(session, tab, stamp, "png")
}

/// The same name for a file of another kind.
pub fn named(session: &str, tab: &str, stamp: &str, ext: &str) -> String {
    let safe = |s: &str| -> String {
        s.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect()
    };
    format!("{}-{}-{}.{ext}", safe(session), safe(tab), safe(stamp))
}

/// Writes the screenshot to `dir/name`, the folder made where missing.
pub fn save(dir: &Path, name: &str, shot: &Screenshot) -> Result<PathBuf, String> {
    let fail = |e: &dyn std::fmt::Display| format!("画像を保存できません: {e}");
    std::fs::create_dir_all(dir).map_err(|e| fail(&e))?;
    let path = dir.join(name);
    let file = std::fs::File::create(&path).map_err(|e| fail(&e))?;
    let mut enc = png::Encoder::new(
        std::io::BufWriter::new(file),
        shot.size.width,
        shot.size.height,
    );
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(|e| fail(&e))?;
    w.write_image_data(&shot.rgba).map_err(|e| fail(&e))?;
    w.finish().map_err(|e| fail(&e))?;
    Ok(path)
}

/// Writes `text` to `dir/name`, the folder made where missing.
pub fn save_text(dir: &Path, name: &str, text: &str) -> Result<PathBuf, String> {
    write(dir, name, text.as_bytes()).map_err(|e| format!("CSV を保存できません: {e}"))
}

/// Writes `bytes` to `dir/name`, the folder made where missing.
pub fn save_bytes(dir: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    write(dir, name, bytes).map_err(|e| format!("レポートを保存できません: {e}"))
}

/// Writes a MoTeC log to `dir/name` and its lap beacons beside it
/// (`.ldx`).
pub fn save_log(dir: &Path, name: &str, ld: &[u8], ldx: &str) -> Result<PathBuf, String> {
    let fail = |e: std::io::Error| format!("MoTeC 形式で保存できません: {e}");
    let path = write(dir, name, ld).map_err(fail)?;
    std::fs::write(path.with_extension("ldx"), ldx).map_err(fail)?;
    Ok(path)
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(name);
    std::fs::write(&path, bytes)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_log_is_written_with_its_beacons_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = save_log(&dir.path().join(DIR), "a.ld", b"LD", "<x/>").unwrap();
        assert_eq!(path, dir.path().join(DIR).join("a.ld"));
        assert_eq!(std::fs::read(&path).unwrap(), b"LD");
        assert_eq!(
            std::fs::read_to_string(path.with_extension("ldx")).unwrap(),
            "<x/>"
        );
        let blocked = dir.path().join("file");
        std::fs::write(&blocked, "").unwrap();
        let e = save_log(&blocked, "a.ld", b"", "").unwrap_err();
        assert!(e.starts_with("MoTeC 形式で保存できません: "), "{e}");
    }

    #[test]
    fn a_text_is_written_where_asked() {
        let dir = tempfile::tempdir().unwrap();
        let path = save_text(&dir.path().join(DIR), "a.csv", "x,y\n").unwrap();
        assert_eq!(path, dir.path().join(DIR).join("a.csv"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "x,y\n");
        // A folder where the file should go: not written.
        std::fs::create_dir_all(dir.path().join("b.csv")).unwrap();
        assert!(
            save_text(dir.path(), "b.csv", "")
                .unwrap_err()
                .starts_with("CSV を保存できません")
        );
    }

    #[test]
    fn a_name_keeps_to_safe_letters() {
        assert_eq!(
            name("20261210-090000-race demo", "Board", "20261213 151200"),
            "20261210-090000-race_demo-Board-20261213_151200.png"
        );
    }

    #[test]
    fn the_picture_reads_back_as_taken() {
        let dir = tempfile::tempdir().unwrap();
        let px: Vec<u8> = vec![255, 0, 0, 255, 0, 255, 0, 255];
        let shot = Screenshot::new(px.clone(), iced::Size::new(2, 1), 2.0);
        let path = save(&dir.path().join(DIR), "a.png", &shot).unwrap();
        assert_eq!(path, dir.path().join(DIR).join("a.png"));
        let dec = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&path).unwrap()));
        let mut r = dec.read_info().unwrap();
        let mut buf = vec![0; r.output_buffer_size().unwrap()];
        let info = r.next_frame(&mut buf).unwrap();
        assert_eq!((info.width, info.height), (2, 1));
        assert_eq!(&buf[..info.buffer_size()], &px[..]);
        let bad = Screenshot::new(px, iced::Size::new(3, 1), 1.0);
        assert!(
            save(dir.path(), "b.png", &bad)
                .unwrap_err()
                .starts_with("画像を保存できません")
        );
    }
}
