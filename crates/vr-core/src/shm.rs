//! Named shared memory that a game writes and adapters only read.
//!
//! [`Mapped`] opens a Win32 file mapping read-only; [`MemoryImage`] is the
//! same thing held in memory, for tests and fake games. Adapters read through
//! [`SharedMemory`] and never know which one they have.

use std::sync::{Arc, Mutex};

use crate::SourceError;

/// A readable memory image.
pub trait SharedMemory: Send {
    /// Copy `len` bytes at `offset`, or `None` if out of bounds.
    fn read(&self, offset: usize, len: usize) -> Option<Vec<u8>>;

    /// Copy up to `len` bytes at `offset`: fewer when the mapping is smaller
    /// (an older game version), `None` when `offset` is past its end.
    fn read_upto(&self, offset: usize, len: usize) -> Option<Vec<u8>> {
        let len = match self.size() {
            Some(n) => len.min(n.checked_sub(offset)?),
            None => len,
        };
        self.read(offset, len)
    }

    /// Bytes mapped, when known.
    fn size(&self) -> Option<usize> {
        None
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::Memory::{
        FILE_MAP_READ, MEMORY_BASIC_INFORMATION, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
        OpenFileMappingW, UnmapViewOfFile, VirtualQuery,
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// A live mapping, read-only.
    pub struct Mapped {
        mapping: HANDLE,
        view: MEMORY_MAPPED_VIEW_ADDRESS,
        size: usize,
    }

    // The handle and the read-only view are safe to use from any thread.
    unsafe impl Send for Mapped {}

    impl Mapped {
        /// Opens the mapping `name`. `missing` says what to do when it does
        /// not exist (the game is not running, or its option is off).
        pub fn open(name: &str, missing: &str) -> Result<Self, SourceError> {
            let wname = wide(name);
            // SAFETY: plain Win32 calls with a valid NUL-terminated name; the
            // handle and view are checked and released in Drop.
            unsafe {
                let mapping = OpenFileMappingW(FILE_MAP_READ, 0, wname.as_ptr());
                if mapping.is_null() {
                    return Err(SourceError::NotRunning(missing.to_string()));
                }
                let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0);
                if view.Value.is_null() {
                    CloseHandle(mapping);
                    return Err(SourceError::Io(std::io::Error::last_os_error()));
                }
                let mut info: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
                let got = VirtualQuery(
                    view.Value,
                    &mut info,
                    std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
                );
                let size = if got == 0 { 0 } else { info.RegionSize };
                Ok(Self {
                    mapping,
                    view,
                    size,
                })
            }
        }
    }

    impl SharedMemory for Mapped {
        fn read(&self, offset: usize, len: usize) -> Option<Vec<u8>> {
            let end = offset.checked_add(len)?;
            if end > self.size {
                return None;
            }
            let mut out = vec![0u8; len];
            // SAFETY: bounds checked against the mapped region size above.
            // The game may write concurrently; callers check a sequence
            // number before and after.
            unsafe {
                std::ptr::copy_nonoverlapping(
                    (self.view.Value as *const u8).add(offset),
                    out.as_mut_ptr(),
                    len,
                );
            }
            Some(out)
        }

        fn size(&self) -> Option<usize> {
            Some(self.size)
        }
    }

    impl Drop for Mapped {
        fn drop(&mut self) {
            // SAFETY: releasing resources acquired in `open`.
            unsafe {
                UnmapViewOfFile(self.view);
                CloseHandle(self.mapping);
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    /// Shared memory games only run on Windows.
    pub struct Mapped(pub(super) ());

    impl Mapped {
        pub fn open(name: &str, _missing: &str) -> Result<Self, SourceError> {
            Err(SourceError::Unsupported(format!(
                "shared memory {name} is only available on Windows"
            )))
        }
    }

    impl SharedMemory for Mapped {
        fn read(&self, _offset: usize, _len: usize) -> Option<Vec<u8>> {
            None
        }
    }
}

pub use imp::Mapped;

/// An image in memory, shared so a test can change it under a source.
#[derive(Debug, Clone, Default)]
pub struct MemoryImage(pub Arc<Mutex<Vec<u8>>>);

impl MemoryImage {
    pub fn new(bytes: Vec<u8>) -> Self {
        Self(Arc::new(Mutex::new(bytes)))
    }

    pub fn set(&self, bytes: Vec<u8>) {
        if let Ok(mut b) = self.0.lock() {
            *b = bytes;
        }
    }
}

impl SharedMemory for MemoryImage {
    fn read(&self, offset: usize, len: usize) -> Option<Vec<u8>> {
        let b = self.0.lock().ok()?;
        b.get(offset..offset.checked_add(len)?).map(<[u8]>::to_vec)
    }

    fn size(&self) -> Option<usize> {
        self.0.lock().ok().map(|b| b.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_image_reads_in_bounds_only() {
        let m = MemoryImage::new(vec![1, 2, 3, 4]);
        assert_eq!(m.read(1, 2), Some(vec![2, 3]));
        assert_eq!(m.read(3, 2), None);
        assert_eq!(m.read(usize::MAX, 2), None);
        assert_eq!(m.size(), Some(4));
        m.set(vec![9; 8]);
        assert_eq!(m.read(6, 2), Some(vec![9, 9]));
    }

    #[test]
    fn read_upto_stops_at_the_end() {
        let m = MemoryImage::new(vec![1, 2, 3, 4]);
        assert_eq!(m.read_upto(2, 10), Some(vec![3, 4]));
        assert_eq!(m.read_upto(4, 10), Some(vec![]));
        assert_eq!(m.read_upto(5, 10), None);
        assert_eq!(m.read_upto(0, 2), Some(vec![1, 2]));
    }

    #[cfg(not(windows))]
    #[test]
    fn live_mapping_is_windows_only() {
        let Err(SourceError::Unsupported(msg)) = Mapped::open("Local\\x", "start it") else {
            panic!("opened");
        };
        assert!(msg.contains("Local\\x"));
        assert_eq!(Mapped(()).read(0, 1), None);
        assert_eq!(Mapped(()).size(), None);
        assert_eq!(Mapped(()).read_upto(0, 1), None);
    }
}
