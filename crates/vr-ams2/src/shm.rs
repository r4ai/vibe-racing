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
    }
}

impl SharedMemory for Mapped {
    fn read(&self, offset: usize, len: usize) -> Option<Vec<u8>> {
        self.0.read(offset, len)
    }

    fn len(&self) -> Option<usize> {
        self.0.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(windows))]
    #[test]
    fn live_mapping_is_windows_only() {
        assert!(
            matches!(Mapped::open(), Err(SourceError::Unsupported(m)) if m.contains("$pcars2$"))
        );
    }
}
