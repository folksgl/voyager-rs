//! Voyager's only `unsafe` code (INVARIANT 1, D-2): the two memory primitives the
//! transposition table (D-19) needs and safe Rust can't express.
//!
//! - [`prefetch`] starts loading a cache line before the search reads it. The search calls it
//!   on the child's bucket as soon as a move is made, so the load overlaps the accumulator
//!   update instead of stalling the probe.
//! - [`CacheLines`] is the table's memory: a zeroed array of 64-byte lines. On Linux it is its
//!   own anonymous mapping, aligned to 2 MiB and advised `MADV_HUGEPAGE`, so the kernel can back
//!   it with transparent huge pages: one TLB entry per 2 MiB instead of one per 4 KiB.
//!   Elsewhere it is an ordinary allocation aligned to a line.
//!
//! The package is a leaf. It depends on nothing of the engine's and holds no chess logic, so
//! the audit surface is this file.

use std::alloc::{Layout, handle_alloc_error};
use std::fmt;
use std::ops::Deref;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU64, Ordering};

/// The words in a [`CacheLine`].
pub const LINE_WORDS: usize = 8;

/// One 64-byte cache line of atomic words. All-zero bits are a valid value, which is what lets
/// [`CacheLines`] hand out memory it zeroed itself.
#[derive(Debug, Default)]
#[repr(C, align(64))]
pub struct CacheLine(pub [AtomicU64; LINE_WORDS]);

const _: () = assert!(size_of::<CacheLine>() == 64 && align_of::<CacheLine>() == 64);

/// Asks the processor to start loading the cache line that holds `value` into every cache
/// level. A hint and nothing more: it never faults, never waits for the load, and changes no
/// value. A no-op off x86-64.
#[allow(unsafe_code)]
pub fn prefetch<T>(value: &T) {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: `_mm_prefetch` needs SSE, which every x86-64 processor has: it is part of the
    // x86-64 baseline, so every x86-64 target enables it. A prefetch reads nothing the program
    // can observe and cannot fault, whatever the address. This one is a live reference anyway.
    unsafe {
        use std::arch::x86_64::{_MM_HINT_T0, _mm_prefetch};
        _mm_prefetch::<_MM_HINT_T0>(std::ptr::from_ref(value).cast::<i8>());
    }
    #[cfg(not(target_arch = "x86_64"))]
    let _ = value;
}

/// A zeroed, fixed-length array of [`CacheLine`]s that threads share: a `Box<[CacheLine]>`
/// placed where huge pages can back it.
///
/// Every page is written before [`CacheLines::zeroed`] returns, so a large table costs its time
/// when it is built rather than during the first search (D-19).
pub struct CacheLines {
    /// The first line: aligned to 64 bytes, and to 2 MiB on Linux when the array spans one.
    lines: NonNull<CacheLine>,
    len: usize,
    /// The memory `lines` lives in, freed when this drops. `None` for an empty array.
    _memory: Option<os::Memory>,
}

impl CacheLines {
    /// `len` zeroed lines.
    ///
    /// # Panics
    ///
    /// If `len` lines don't fit in the address space. Running out of memory aborts, as it does
    /// for a `Vec` ([`handle_alloc_error`]).
    #[must_use]
    pub fn zeroed(len: usize) -> Self {
        if len == 0 {
            return Self {
                lines: NonNull::dangling(),
                len: 0,
                _memory: None,
            };
        }
        let Ok(layout) = Layout::array::<CacheLine>(len) else {
            panic!("{len} cache lines don't fit in the address space");
        };
        let Some((memory, start)) = os::Memory::zeroed(layout.size()) else {
            handle_alloc_error(layout);
        };
        let lines = Self {
            lines: start.cast(),
            len,
            _memory: Some(memory),
        };
        // The memory reads as zero already. Writing a word of every line backs every page now.
        for line in lines.iter() {
            line.0[0].store(0, Ordering::Relaxed);
        }
        lines
    }
}

impl Deref for CacheLines {
    type Target = [CacheLine];

    #[allow(unsafe_code)]
    fn deref(&self) -> &[CacheLine] {
        // SAFETY: `lines` points to `len` lines in memory that `self` owns until it drops, and
        // the slice borrows `self`, so it can't outlive them. The memory is aligned to at least
        // 64 bytes and reads as zero, and all-zero bits are a valid `CacheLine`. Its size came
        // from `Layout::array`, so it is at most `isize::MAX`. Only shared references are ever
        // made, and every field behind them is atomic. An empty array's pointer is dangling but
        // aligned, which is valid for a slice of length 0.
        unsafe { std::slice::from_raw_parts(self.lines.as_ptr(), self.len) }
    }
}

// SAFETY: `CacheLines` owns its memory as a `Box<[CacheLine]>` would, and `CacheLine` is `Send`:
// its only fields are atomics.
#[allow(unsafe_code)]
unsafe impl Send for CacheLines {}

// SAFETY: as for `Send`. `CacheLine` is `Sync`, and `CacheLines` hands out nothing but shared
// references to its lines.
#[allow(unsafe_code)]
unsafe impl Sync for CacheLines {}

impl fmt::Debug for CacheLines {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CacheLines")
            .field("len", &self.len)
            .finish_non_exhaustive()
    }
}

/// Linux: an anonymous mapping, aligned to a huge page and advised to use them.
#[cfg(target_os = "linux")]
mod os {
    use std::ptr::{self, NonNull};

    /// A transparent huge page on x86-64 Linux.
    pub(crate) const HUGE_PAGE: usize = 2 << 20;

    /// An anonymous private mapping, unmapped on drop.
    pub(crate) struct Memory {
        base: NonNull<libc::c_void>,
        len: usize,
    }

    impl Memory {
        /// A mapping holding `bytes` zeroed bytes, `bytes > 0`, and where they start: on a
        /// huge-page boundary, advised `MADV_HUGEPAGE`, when at least one huge page fits.
        /// `None` if the kernel refuses the mapping.
        #[allow(unsafe_code)]
        pub(crate) fn zeroed(bytes: usize) -> Option<(Self, NonNull<u8>)> {
            let huge = bytes >= HUGE_PAGE;
            // Room to slide the start up to the next huge-page boundary.
            let len = if huge {
                bytes.checked_add(HUGE_PAGE)?
            } else {
                bytes
            };
            // SAFETY: a new anonymous private mapping, at an address the kernel picks, aliases
            // no existing memory. The kernel fills it with zeros.
            let base = unsafe {
                libc::mmap(
                    ptr::null_mut(),
                    len,
                    libc::PROT_READ | libc::PROT_WRITE,
                    libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                    -1,
                    0,
                )
            };
            if base == libc::MAP_FAILED {
                return None;
            }
            let memory = Self {
                base: NonNull::new(base)?,
                len,
            };
            let offset = if huge {
                base.cast::<u8>().align_offset(HUGE_PAGE)
            } else {
                0
            };
            // Inside the mapping: `offset < HUGE_PAGE`, and the mapping is that much longer.
            let start = NonNull::new(base.cast::<u8>().wrapping_add(offset))?;
            if huge {
                // Advice only. A kernel without transparent huge pages, or with them off,
                // refuses it, and the table gets ordinary pages.
                // SAFETY: `[start, start + bytes)` lies inside the mapping just made, and
                // `start` is page aligned, being a huge-page boundary. `MADV_HUGEPAGE` changes
                // how the range is backed, never what it holds.
                unsafe { libc::madvise(start.as_ptr().cast(), bytes, libc::MADV_HUGEPAGE) };
            }
            Some((memory, start))
        }
    }

    impl Drop for Memory {
        #[allow(unsafe_code)]
        fn drop(&mut self) {
            // SAFETY: `base` and `len` are what `mmap` returned and was asked for, nothing
            // refers into the mapping once its owner drops, and it is unmapped only here.
            unsafe { libc::munmap(self.base.as_ptr(), self.len) };
        }
    }
}

/// Elsewhere: an ordinary zeroed allocation, aligned to a cache line.
#[cfg(not(target_os = "linux"))]
mod os {
    use std::alloc::{self, Layout};
    use std::ptr::NonNull;

    /// A zeroed heap allocation, freed on drop.
    pub(crate) struct Memory {
        base: NonNull<u8>,
        layout: Layout,
    }

    impl Memory {
        /// `bytes` zeroed bytes, `bytes > 0`, aligned to 64. `None` if the allocator fails.
        #[allow(unsafe_code)]
        pub(crate) fn zeroed(bytes: usize) -> Option<(Self, NonNull<u8>)> {
            let layout = Layout::from_size_align(bytes, 64).ok()?;
            // SAFETY: `layout`'s size is nonzero: the caller passes `bytes > 0`.
            let base = NonNull::new(unsafe { alloc::alloc_zeroed(layout) })?;
            Some((Self { base, layout }, base))
        }
    }

    impl Drop for Memory {
        #[allow(unsafe_code)]
        fn drop(&mut self) {
            // SAFETY: `base` came from `alloc_zeroed` with this same `layout`, and is freed only
            // here.
            unsafe { alloc::dealloc(self.base.as_ptr(), self.layout) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines spanning more than one huge page.
    const HUGE_LEN: usize = (3 << 20) / size_of::<CacheLine>() + 5;

    #[test]
    fn lines_start_zeroed_aligned_and_writable() {
        for len in [1, 7, 4096, HUGE_LEN] {
            let lines = CacheLines::zeroed(len);
            assert_eq!(lines.len(), len);
            assert!(
                lines
                    .iter()
                    .all(|line| { line.0.iter().all(|word| word.load(Ordering::Relaxed) == 0) })
            );
            let start = lines.as_ptr().addr();
            assert_eq!(start % 64, 0, "{len} lines");
            #[cfg(target_os = "linux")]
            if len == HUGE_LEN {
                assert_eq!(start % os::HUGE_PAGE, 0, "{len} lines");
            }
            lines[0].0[0].store(1, Ordering::Relaxed);
            lines[len - 1].0[LINE_WORDS - 1].store(u64::MAX, Ordering::Relaxed);
            assert_eq!(lines[0].0[0].load(Ordering::Relaxed), 1);
            assert_eq!(
                lines[len - 1].0[LINE_WORDS - 1].load(Ordering::Relaxed),
                u64::MAX
            );
        }
    }

    #[test]
    fn an_empty_array_owns_nothing() {
        let lines = CacheLines::zeroed(0);
        assert!(lines.is_empty());
        assert_eq!(lines.iter().count(), 0);
    }

    #[test]
    fn a_prefetch_changes_nothing() {
        let value = 0x5eed_u64;
        prefetch(&value);
        assert_eq!(value, 0x5eed);
        let lines = CacheLines::zeroed(2);
        prefetch(&lines[1]);
        assert_eq!(lines[1].0[0].load(Ordering::Relaxed), 0);
    }

    #[test]
    fn threads_share_the_lines() {
        const fn shareable<T: Send + Sync>() {}
        shareable::<CacheLines>();
        let lines = CacheLines::zeroed(HUGE_LEN);
        std::thread::scope(|scope| {
            for word in 0..LINE_WORDS {
                let lines = &lines;
                scope.spawn(move || {
                    for line in lines.iter() {
                        line.0[word].store(word as u64 + 1, Ordering::Relaxed);
                    }
                });
            }
        });
        assert!(lines.iter().all(|line| {
            (0..LINE_WORDS).all(|word| line.0[word].load(Ordering::Relaxed) == word as u64 + 1)
        }));
    }
}
