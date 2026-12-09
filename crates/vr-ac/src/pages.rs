//! Access to the shared-memory pages.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use vr_core::SourceError;
use vr_core::shm::{self, SharedMemory};

use crate::layout::{CREWCHIEF, GRAPHICS, PHYSICS, STATIC, VEHICLE};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Page {
    Physics,
    Graphics,
    Static,
    /// Written by CrewChief's in-game app, when it runs.
    CrewChief,
}

impl Page {
    pub const ALL: [Self; 4] = [Self::Physics, Self::Graphics, Self::Static, Self::CrewChief];

    pub fn mapping_name(self) -> &'static str {
        match self {
            Self::Physics => "Local\\acpmf_physics",
            Self::Graphics => "Local\\acpmf_graphics",
            Self::Static => "Local\\acpmf_static",
            Self::CrewChief => "Local\\acpmf_crewchief",
        }
    }

    /// What is worth copying: the struct, or for CrewChief the head and up to
    /// 128 cars (the bigger of its two versions).
    pub fn size(self) -> usize {
        match self {
            Self::Physics => PHYSICS.size,
            Self::Graphics => GRAPHICS.size,
            Self::Static => STATIC.size,
            Self::CrewChief => CREWCHIEF.size + 128 * VEHICLE.size,
        }
    }
}

/// The game's pages. Implemented by the live Win32 mappings and by
/// [`MemoryPages`] in tests.
pub trait Pages: Send {
    /// Copy up to `len` bytes of a page from `offset`; `None` when the page
    /// does not exist.
    fn read(&mut self, page: Page, offset: usize, len: usize) -> Option<Vec<u8>>;
}

/// Pages held in memory, shared so a test can change them under a source.
#[derive(Debug, Clone, Default)]
pub struct MemoryPages(pub Arc<Mutex<HashMap<Page, Vec<u8>>>>);

impl MemoryPages {
    pub fn set(&self, page: Page, bytes: Vec<u8>) {
        if let Ok(mut m) = self.0.lock() {
            m.insert(page, bytes);
        }
    }

    pub fn remove(&self, page: Page) {
        if let Ok(mut m) = self.0.lock() {
            m.remove(&page);
        }
    }
}

impl Pages for MemoryPages {
    fn read(&mut self, page: Page, offset: usize, len: usize) -> Option<Vec<u8>> {
        let m = self.0.lock().ok()?;
        let b = m.get(&page)?;
        let end = offset.checked_add(len)?.min(b.len());
        Some(b.get(offset..end)?.to_vec())
    }
}

/// The live pages of a running Assetto Corsa.
pub struct Mapped {
    views: HashMap<Page, shm::Mapped>,
    /// CrewChief's app may start later; look for it now and then.
    crewchief_tried: Option<Instant>,
}

impl Mapped {
    pub fn open() -> Result<Self, SourceError> {
        let mut views = HashMap::new();
        for p in [Page::Physics, Page::Graphics, Page::Static] {
            let v = shm::Mapped::open(p.mapping_name(), MISSING).map_err(|e| match e {
                SourceError::Unsupported(_) => SourceError::Unsupported(
                    "Assetto Corsa shared memory is only available on Windows (use --game ac-udp from another machine)".into(),
                ),
                e => e,
            })?;
            views.insert(p, v);
        }
        let mut m = Self {
            views,
            crewchief_tried: None,
        };
        m.find_crewchief();
        Ok(m)
    }

    fn find_crewchief(&mut self) {
        if self.views.contains_key(&Page::CrewChief)
            || self
                .crewchief_tried
                .is_some_and(|t| t.elapsed() < Duration::from_secs(5))
        {
            return;
        }
        self.crewchief_tried = Some(Instant::now());
        if let Ok(v) = shm::Mapped::open(Page::CrewChief.mapping_name(), MISSING) {
            self.views.insert(Page::CrewChief, v);
        }
    }
}

const MISSING: &str =
    "Assetto Corsa shared memory not found (is the game running and are you on track?)";

impl Pages for Mapped {
    fn read(&mut self, page: Page, offset: usize, len: usize) -> Option<Vec<u8>> {
        if page == Page::CrewChief {
            self.find_crewchief();
        }
        // The game may write meanwhile; the source checks the packet ids
        // around it.
        self.views.get(&page)?.read_upto(offset, len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_pages_read_what_exists() {
        let mut m = MemoryPages::default();
        assert_eq!(m.read(Page::Static, 0, 4), None);
        m.set(Page::Static, vec![1, 2, 3, 4, 5]);
        assert_eq!(m.read(Page::Static, 1, 2), Some(vec![2, 3]));
        assert_eq!(m.read(Page::Static, 3, 10), Some(vec![4, 5]), "cut short");
        assert_eq!(m.read(Page::Static, 6, 1), None, "beyond the end");
        m.remove(Page::Static);
        assert_eq!(m.read(Page::Static, 0, 1), None);
        let names: Vec<&str> = Page::ALL.iter().map(|p| p.mapping_name()).collect();
        assert_eq!(
            names,
            [
                "Local\\acpmf_physics",
                "Local\\acpmf_graphics",
                "Local\\acpmf_static",
                "Local\\acpmf_crewchief"
            ]
        );
        assert_eq!(Page::Graphics.size(), 296);
        assert_eq!(Page::CrewChief.size(), 520 + 128 * 228);
    }

    #[cfg(not(windows))]
    #[test]
    fn live_pages_need_windows() {
        let Err(e) = Mapped::open() else {
            panic!("opened")
        };
        assert!(
            matches!(e, SourceError::Unsupported(ref m) if m.contains("ac-udp")),
            "{e}"
        );
    }
}
