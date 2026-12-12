use bytemuck::Pod;
use nix::sys::memfd::{MFdFlags, memfd_create};
use nix::sys::mman::{self, MapFlags, ProtFlags, munmap};
use nix::unistd::{SysconfVar, ftruncate, sysconf};

use std::ffi::c_void;
use std::fmt;
use std::num::NonZeroUsize;
use std::os::fd::OwnedFd;
use std::ptr::NonNull;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum DoublemapError {
    #[error("Size of T cannot be zero")]
    ZeroSizedType,
    #[error("Size of T ({0} bytes) does not divide the page size ({1} bytes)")]
    SizeNotPageDivisor(usize, usize),
    #[error("Overflow")]
    Overflow,
    #[error("Failed to determine page size")]
    PageSize,
    #[error("{0}")]
    Nix(#[from] nix::Error),
}

/// A buffer of `capacity` elements mapped twice, back to back, so that any
/// run of up to `capacity` elements starting anywhere in the first copy is
/// contiguous in memory.
///
/// Element `i` and element `i + capacity` are the same memory. To keep that
/// from ever being visible as two live references, the only safe views are
/// `window` and `window_mut`, which are at most `capacity` long and therefore
/// never contain the same element twice.
pub struct Doublemap<T> {
    ptr: NonNull<T>,
    // Length of one mapping in elements; the mirror follows directly after.
    capacity: usize,
    // Length of one mapping in bytes (a whole number of pages).
    bytes: usize,
    // Keeps the memfd alive as long as the mappings exist.
    _fd: OwnedFd,
}

impl<T> fmt::Debug for Doublemap<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Doublemap")
            .field("ptr", &self.ptr)
            .field("capacity", &self.capacity)
            .finish()
    }
}

/// Unmaps a reserved address range unless it is handed over to a `Doublemap`.
struct Reservation {
    addr: NonNull<c_void>,
    len: usize,
}

impl Drop for Reservation {
    fn drop(&mut self) {
        // SAFETY: the range was returned by mmap with this length and nothing
        // else refers to it yet.
        unsafe {
            let _ = munmap(self.addr, self.len);
        }
    }
}

/// `T: Pod` because the memory starts out zero-filled and is exposed as `T`
/// without ever being written: all-zero bytes must be a valid value.
impl<T: Pod> Doublemap<T> {
    /// `capacity` is in elements and is rounded up to a whole number of
    /// pages. The size of `T` must divide the page size, so that the mirror
    /// starts on an element boundary.
    pub fn new(capacity: usize) -> Result<Self, DoublemapError> {
        let size_of_t = std::mem::size_of::<T>();
        if size_of_t == 0 {
            return Err(DoublemapError::ZeroSizedType);
        }

        let page_size = sysconf(SysconfVar::PAGE_SIZE)?.ok_or(DoublemapError::PageSize)? as usize;
        if !page_size.is_multiple_of(size_of_t) {
            return Err(DoublemapError::SizeNotPageDivisor(size_of_t, page_size));
        }

        let capacity_bytes = capacity
            .checked_mul(size_of_t)
            .ok_or(DoublemapError::Overflow)?;

        // Round up to page boundary
        let aligned = capacity_bytes
            .div_ceil(page_size)
            .checked_mul(page_size)
            .ok_or(DoublemapError::Overflow)?;
        let total = aligned
            .checked_mul(2)
            .and_then(NonZeroUsize::new)
            .ok_or(DoublemapError::Overflow)?;
        let half = NonZeroUsize::new(aligned).ok_or(DoublemapError::Overflow)?;
        let file_len = i64::try_from(aligned).map_err(|_| DoublemapError::Overflow)?;

        // Create anonymous file and size it
        let fd = memfd_create(c"doublemap", MFdFlags::MFD_CLOEXEC)?;
        ftruncate(&fd, file_len)?;

        // Reserve contiguous virtual address space (PROT_NONE = no access yet)
        // SAFETY: an anonymous mapping at an address chosen by the kernel.
        let reserved = unsafe {
            mman::mmap_anonymous(None, total, ProtFlags::PROT_NONE, MapFlags::MAP_PRIVATE)?
        };
        let reservation = Reservation {
            addr: reserved,
            len: total.get(),
        };

        let rw = ProtFlags::PROT_READ | ProtFlags::PROT_WRITE;
        let shared_fixed = MapFlags::MAP_SHARED | MapFlags::MAP_FIXED;

        // First half: map the memfd at the start of the reserved region.
        // SAFETY: MAP_FIXED only replaces pages inside our own reservation.
        let first_addr = NonZeroUsize::new(reserved.as_ptr() as usize).unwrap();
        let first = unsafe { mman::mmap(Some(first_addr), half, rw, shared_fixed, &fd, 0)? };

        // Second half (mirror): the same memfd right after the first half.
        // SAFETY: as above; the address is still inside the reservation.
        let mirror_addr = NonZeroUsize::new(first.as_ptr() as usize + aligned).unwrap();
        unsafe { mman::mmap(Some(mirror_addr), half, rw, shared_fixed, &fd, 0)? };

        // Both halves are mapped; from here on `Doublemap::drop` unmaps them.
        std::mem::forget(reservation);

        Ok(Self {
            ptr: first.cast(),
            capacity: aligned / size_of_t,
            bytes: aligned,
            _fd: fd,
        })
    }

    /// Number of distinct elements. The mirror doubles the addressable range,
    /// not the capacity.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Pointer to `2 * capacity()` readable elements, the second half
    /// mirroring the first.
    #[inline(always)]
    pub fn as_ptr(&self) -> *const T {
        self.ptr.as_ptr()
    }

    /// Pointer to `2 * capacity()` writable elements, the second half
    /// mirroring the first.
    #[inline(always)]
    pub fn as_mut_ptr(&mut self) -> *mut T {
        self.ptr.as_ptr()
    }

    /// `len` consecutive elements starting at `start`, wrapping around the
    /// end of the buffer but contiguous in memory.
    ///
    /// Panics unless `start < capacity()` and `len <= capacity()`.
    #[inline]
    pub fn window(&self, start: usize, len: usize) -> &[T] {
        assert!(start < self.capacity && len <= self.capacity);
        // SAFETY: start + len <= 2 * capacity, all of which is mapped, and
        // len <= capacity so no element appears twice in the slice.
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr().add(start), len) }
    }

    /// Mutable counterpart of `window`.
    #[inline]
    pub fn window_mut(&mut self, start: usize, len: usize) -> &mut [T] {
        assert!(start < self.capacity && len <= self.capacity);
        // SAFETY: as for `window`; `&mut self` rules out any other view.
        unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr().add(start), len) }
    }
}

// SAFETY: Doublemap owns the mapped region exclusively. It is safe to send or
// share if T is, just like Vec<T>.
unsafe impl<T: Send> Send for Doublemap<T> {}
unsafe impl<T: Sync> Sync for Doublemap<T> {}

impl<T> Drop for Doublemap<T> {
    fn drop(&mut self) {
        // SAFETY: both mappings were created in `new` with exactly this
        // extent, and no reference into them outlives `self`.
        unsafe {
            let _ = munmap(self.ptr.cast(), self.bytes * 2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use num_complex::Complex32;

    fn page_size() -> usize {
        sysconf(SysconfVar::PAGE_SIZE).unwrap().unwrap() as usize
    }

    #[test]
    fn capacity_is_rounded_up_to_pages() {
        let doublemap = Doublemap::<u8>::new(1000).unwrap();
        assert_eq!(doublemap.capacity(), page_size());

        let doublemap = Doublemap::<Complex32>::new(1).unwrap();
        assert_eq!(doublemap.capacity(), page_size() / 8);
    }

    #[test]
    fn writes_show_up_in_the_mirror() {
        let mut doublemap = Doublemap::<u32>::new(1024).unwrap();
        let capacity = doublemap.capacity();

        for (i, x) in doublemap.window_mut(0, capacity).iter_mut().enumerate() {
            *x = i as u32;
        }

        // A window that starts near the end runs on into the mirror.
        let start = capacity - 3;
        let window = doublemap.window(start, 8);
        let expected: Vec<u32> = (0..8).map(|i| ((start + i) % capacity) as u32).collect();
        assert_eq!(window, expected.as_slice());
    }

    #[test]
    fn writes_through_the_mirror_wrap_around() {
        let mut doublemap = Doublemap::<Complex32>::new(512).unwrap();
        let capacity = doublemap.capacity();

        let start = capacity - 2;
        for (i, x) in doublemap.window_mut(start, 4).iter_mut().enumerate() {
            *x = Complex32::new(i as f32 + 1.0, 0.0);
        }

        let all = doublemap.window(0, capacity);
        assert_eq!(all[capacity - 2].re, 1.0);
        assert_eq!(all[capacity - 1].re, 2.0);
        assert_eq!(all[0].re, 3.0);
        assert_eq!(all[1].re, 4.0);
    }

    #[test]
    fn starts_zeroed() {
        let doublemap = Doublemap::<u64>::new(16).unwrap();
        assert!(
            doublemap
                .window(0, doublemap.capacity())
                .iter()
                .all(|&x| x == 0)
        );
    }

    #[test]
    fn element_size_must_divide_page_size() {
        assert!(matches!(
            Doublemap::<[u8; 3]>::new(16),
            Err(DoublemapError::SizeNotPageDivisor(3, _))
        ));
    }

    #[test]
    #[should_panic]
    fn window_longer_than_capacity_is_refused() {
        let doublemap = Doublemap::<u8>::new(16).unwrap();
        let _ = doublemap.window(0, doublemap.capacity() + 1);
    }
}
