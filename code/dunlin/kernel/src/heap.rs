//! The kernel heap: memory handed out while dunlin runs, so that
//! `Box`, `Vec` and `String` work. It lives at its own virtual
//! addresses, from HEAP_START up, and takes a frame from the frame
//! allocator for each new page it needs.
//!
//! Blocks come in sizes 16, 32, 64, ... bytes (powers of two). A freed
//! block goes on a free list for its size, and the next request of that
//! size takes it back. When a list is empty, the block is cut fresh
//! from the top of the heap (a "bump" pointer that only moves up).

use crate::frame::{self, FRAME};
use crate::paging::{self, R, W};
use crate::trap;
use core::alloc::{GlobalAlloc, Layout};
use core::cell::UnsafeCell;

/// Where the heap starts: an address with no RAM or device behind it
/// (QEMU's `virt` RAM ends far below), so only our mapping gives it
/// meaning. It is 128 GiB, inside Sv39's 256 GiB lower half.
pub const HEAP_START: usize = 0x20_0000_0000;

/// Sizes 2^4 (16 bytes) to 2^30 (1 GiB): one free list for each.
const MIN_SHIFT: usize = 4;
const CLASSES: usize = 27;

pub struct Heap {
    free: [usize; CLASSES], // the first free block of each size, or 0
    top: usize,             // the bump pointer: never handed out yet
    mapped: usize,          // pages are mapped up to here
}

/// The heap dunlin uses, wrapped so it can live in a `static`.
pub struct KernelHeap(UnsafeCell<Heap>);

// SAFETY: one CPU, and a trap handler never allocates, so only one
// piece of code uses the heap at a time.
unsafe impl Sync for KernelHeap {}

#[global_allocator]
static HEAP: KernelHeap = KernelHeap(UnsafeCell::new(Heap {
    free: [0; CLASSES],
    top: HEAP_START,
    mapped: HEAP_START,
}));

/// The size class of a request: the smallest power of two (at least
/// 16) that holds `size` bytes aligned to `align`.
fn class(layout: Layout) -> usize {
    let size = layout.size().max(layout.align()).max(1 << MIN_SHIFT);
    size.next_power_of_two().trailing_zeros() as usize - MIN_SHIFT
}

impl Heap {
    fn alloc(&mut self, layout: Layout) -> *mut u8 {
        let c = class(layout);
        if c >= CLASSES || layout.align() > FRAME || paging::root() == 0 {
            return core::ptr::null_mut(); // Rust reports the failure
        }
        let block = self.free[c];
        if block != 0 {
            // SAFETY: a free block keeps the next free one in its first
            // 8 bytes, and its page is still mapped.
            self.free[c] = unsafe { (block as *const usize).read() };
            return block as *mut u8;
        }
        let size = 1 << (c + MIN_SHIFT);
        let start = self.top.next_multiple_of(size.min(FRAME));
        while self.mapped < start + size {
            let Some(f) = frame::alloc() else {
                return core::ptr::null_mut(); // no RAM left
            };
            paging::map(paging::root(), self.mapped, f, R | W);
            paging::flush(self.mapped);
            self.mapped += FRAME;
        }
        self.top = start + size;
        start as *mut u8
    }

    fn dealloc(&mut self, block: *mut u8, layout: Layout) {
        let c = class(layout);
        // SAFETY: the block is ours again and at least 16 bytes long:
        // store the old head in it, and make it the head.
        unsafe { (block as *mut usize).write(self.free[c]) };
        self.free[c] = block as usize;
    }

    /// Bytes of heap mapped so far (whole pages).
    pub fn mapped(&self) -> usize {
        self.mapped - HEAP_START
    }
}

// Chapter 5: tasks allocate too, and a tick may switch tasks in the
// middle of an allocation. With interrupts off, it cannot.
unsafe impl GlobalAlloc for KernelHeap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let were_on = trap::interrupts_off();
        // SAFETY: one user at a time: one CPU, interrupts off.
        let block = unsafe { (*self.0.get()).alloc(layout) };
        trap::restore_interrupts(were_on);
        block
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        let were_on = trap::interrupts_off();
        // SAFETY: as in `alloc`; Rust passes the block's own layout.
        unsafe { (*self.0.get()).dealloc(block, layout) };
        trap::restore_interrupts(were_on);
    }
}

/// Bytes of heap mapped so far.
pub fn mapped() -> usize {
    // SAFETY: a read while nobody allocates (one user at a time).
    unsafe { (*HEAP.0.get()).mapped() }
}
