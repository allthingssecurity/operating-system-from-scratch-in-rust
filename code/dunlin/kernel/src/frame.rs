//! The frame allocator: RAM cut into 4 KiB frames, and a free list
//! that hands them out. Each free frame holds, in its first 8 bytes,
//! the address of the next free frame; 0 ends the list.

use core::cell::UnsafeCell;

/// The size of a frame: 4 KiB, the unit Sv39 maps.
pub const FRAME: usize = 4096;

struct FreeList {
    head: usize, // the first free frame, or 0
    free: usize, // how many frames are on the list
}

/// dunlin's one free list. A trap handler never allocates, and there
/// is one CPU, so only one piece of code uses it at a time.
struct Frames(UnsafeCell<FreeList>);

// SAFETY: see above: one user at a time.
unsafe impl Sync for Frames {}

static FRAMES: Frames = Frames(UnsafeCell::new(FreeList { head: 0, free: 0 }));

fn list() -> &'static mut FreeList {
    // SAFETY: one user at a time (see `Frames`), and every function
    // here drops this reference before it returns.
    unsafe { &mut *FRAMES.0.get() }
}

/// Put every frame in `start..end` on the free list. Both ends must
/// be multiples of FRAME, and nothing may use those bytes any more.
pub fn add_range(start: usize, end: usize) {
    // From the top down, so that the lowest frame ends up first.
    for frame in (start..end).step_by(FRAME).rev() {
        free(frame);
    }
}

/// Take a free frame, filled with zeros.
pub fn alloc() -> Option<usize> {
    let list = list();
    let frame = list.head;
    if frame == 0 {
        return None; // out of memory
    }
    // SAFETY: `frame` is on the free list, so it is ours and unused,
    // and its first 8 bytes hold the next free frame.
    unsafe {
        list.head = (frame as *const usize).read();
        core::ptr::write_bytes(frame as *mut u8, 0, FRAME);
    }
    list.free -= 1;
    Some(frame)
}

/// Give a frame back. It must have come from `alloc` (or `add_range`)
/// and nothing may use it after this call.
pub fn free(frame: usize) {
    assert!(
        frame.is_multiple_of(FRAME) && frame != 0,
        "bad frame {frame:#x}"
    );
    let list = list();
    // SAFETY: the frame is ours again (the caller's promise): store
    // the old head in its first 8 bytes, and make it the head.
    unsafe { (frame as *mut usize).write(list.head) };
    list.head = frame;
    list.free += 1;
}

/// How many frames are free now.
pub fn free_count() -> usize {
    list().free
}
