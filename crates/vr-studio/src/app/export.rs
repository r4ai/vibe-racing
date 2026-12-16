//! The screen as a picture: what is shown, saved as a PNG beside the
//! sessions, to send or keep with the setup sheet.

use std::path::{Path, PathBuf};

use super::*;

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

/// Now, as the files of an export are stamped: `20261216-153000`.
fn stamp() -> String {
    chrono::Local::now().format("%Y%m%d-%H%M%S").to_string()
}

impl App {
    /// The run an export is named after; `studio` with none open.
    fn export_session(&self) -> &str {
        self.record.as_ref().map_or("studio", |r| r.id.as_str())
    }

    /// The laps on show as CSV in the exports folder.
    pub(super) fn export_csv(&mut self) {
        let Some(v) = &self.view else {
            return;
        };
        let mut keys: Vec<&str> = v
            .overlay
            .laps
            .iter()
            .flat_map(|l| l.channels.keys().map(String::as_str))
            .collect();
        keys.sort_unstable();
        keys.dedup();
        let text = vr_lab::compare::csv(&v.overlay, &v.names, &keys);
        let session = self.export_session();
        let laps: Vec<String> = v.keys.iter().map(|k| format!("L{}", k.lap)).collect();
        let stamp = stamp();
        let name = named(session, &laps.join("-"), &stamp, "csv");
        match save_text(&self.store.dir().join(DIR), &name, &text) {
            Ok(path) => self.saved = Some(path),
            Err(e) => self.error = Some(e),
        }
    }

    /// The open run as a MoTeC log in the exports folder, off the UI thread.
    pub(super) fn export_ld(&mut self) -> Task<Message> {
        let Some(r) = &self.record else {
            return Task::none();
        };
        let (store, id) = (self.store.clone(), r.id.clone());
        let stamp = stamp();
        Task::perform(
            blocking(move || {
                let log = vr_lab::ld::session(&store, &id, vr_lab::ld::HZ)
                    .map_err(|e| format!("MoTeC 形式で保存できません: {e}"))?;
                save_log(
                    &store.dir().join(DIR),
                    &named(&id, "motec", &stamp, "ld"),
                    &vr_lab::ld::write(&log),
                    &vr_lab::ld::ldx(&log),
                )
            }),
            Message::ExportedLd,
        )
    }

    /// Starts the PDF report: one page a tab, the tabs taken in turn.
    pub(super) fn start_report(&mut self) -> Task<Message> {
        if self.record.is_none() || self.report.is_some() {
            return Task::none();
        }
        // The corner tab needs laps shown.
        let left = REPORT_TABS
            .into_iter()
            .filter(|m| *m != Mode::Brakes || self.view.is_some())
            .rev()
            .collect();
        self.report = Some(Report {
            back: self.mode,
            left,
            pages: Vec::new(),
        });
        self.report_next()
    }

    /// The window as it was, kept as a PNG in the exports folder.
    pub(super) fn keep_shot(&mut self, shot: iced::window::Screenshot) {
        let session = self.export_session();
        let stamp = stamp();
        let name = name(session, &format!("{:?}", self.mode), &stamp);
        match save(&self.store.dir().join(DIR), &name, &shot) {
            Ok(path) => self.saved = Some(path),
            Err(e) => self.error = Some(e),
        }
    }

    /// The next tab of the report shown and its picture asked for once it
    /// is drawn; none left, the pages written as one PDF and the tab the
    /// report began on shown again.
    pub(super) fn report_next(&mut self) -> Task<Message> {
        let Some(r) = &mut self.report else {
            return Task::none();
        };
        if let Some(m) = r.left.pop() {
            self.mode = m;
            // In a block: the timer is made where the runtime runs it.
            return Task::perform(
                async {
                    tokio::time::sleep(std::time::Duration::from_millis(REPORT_SETTLE_MS)).await;
                },
                |()| (),
            )
            .then(|_| iced::window::latest())
            .and_then(iced::window::screenshot)
            .map(Message::ReportPage);
        }
        let Some(r) = self.report.take() else {
            return Task::none();
        };
        self.mode = r.back;
        let pictures: Vec<crate::pdf::Picture> = r
            .pages
            .iter()
            .map(|s| crate::pdf::Picture {
                width: s.size.width,
                height: s.size.height,
                rgba: &s.rgba,
            })
            .collect();
        if pictures.is_empty() {
            return Task::none();
        }
        let session = self.export_session();
        let stamp = stamp();
        let name = named(session, "report", &stamp, "pdf");
        match save_bytes(
            &self.store.dir().join(DIR),
            &name,
            &crate::pdf::write(&pictures),
        ) {
            Ok(path) => self.saved = Some(path),
            Err(e) => self.error = Some(e),
        }
        Task::none()
    }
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
    fn a_stamp_is_the_date_and_time_in_digits() {
        let s = stamp();
        assert_eq!(s.len(), 15);
        assert_eq!(&s[8..9], "-");
        assert!(s.chars().filter(|c| *c != '-').all(|c| c.is_ascii_digit()));
        assert!(s.starts_with("20"));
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
