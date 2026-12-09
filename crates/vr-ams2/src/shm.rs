//! Access to the game's shared memory.

use vr_core::SourceError;

pub use vr_core::shm::{MemoryImage, SharedMemory};

/// The name of the mapping in "Project CARS 2" shared memory mode.
pub const MEM_MAP_NAME: &str = "$pcars2$";

/// The live mapping, read-only.
pub struct Mapped(vr_core::shm::Mapped);

impl Mapped {
    pub fn open() -> Result<Self, SourceError> {
        vr_core::shm::Mapped::open(
            MEM_MAP_NAME,
            "Automobilista 2 telemetry not found (is the game running, with \
             Options > System > Shared Memory set to \"Project CARS 2\"?)",
        )
        .map(Self)
        .map_err(|e| match e {
            SourceError::Unsupported(_) => SourceError::Unsupported(
                "Automobilista 2 telemetry is only available on Windows".into(),
            ),
            e => e,
        })
    }
}

impl SharedMemory for Mapped {
    fn read(&self, offset: usize, len: usize) -> Option<Vec<u8>> {
        self.0.read(offset, len)
    }

    fn size(&self) -> Option<usize> {
        self.0.size()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(windows))]
    #[test]
    fn live_mapping_is_windows_only() {
        assert!(
            matches!(Mapped::open(), Err(SourceError::Unsupported(m)) if m.contains("Automobilista 2"))
        );
    }
}
