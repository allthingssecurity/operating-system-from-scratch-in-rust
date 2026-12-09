//! Chapter 11: the two ways a Linux program asks for more memory.
//! `brk` moves the end of one area that starts just after the program;
//! `mmap` hands out pages anywhere free (here: down from just below the
//! stack), and `munmap` gives them back. Every page is a fresh, zeroed
//! frame, mapped at once.
//!
//!   0x4000_0000   the program (busybox: 0xfd000 bytes)
//!   ...           brk memory, growing up
//!   ...           free
//!   ...           mmap memory, growing down
//!   0x7ffd_f000   one page left unmapped (a guard)
//!   0x7ffe_0000   the stack, 32 pages, up to 0x8000_0000

use crate::exec::{STACK_PAGES, STACK_TOP};
use crate::frame::{self, FRAME};
use crate::paging::{self, R, W, X};
use crate::{files, process, sched, space};

/// mmap's pages come from below here, the top one first.
const MMAP_TOP: usize = STACK_TOP - (STACK_PAGES + 1) * FRAME;

// mmap's arguments (Linux include/uapi/asm-generic/mman-common.h).
const PROT_EXEC: usize = 4;
const MAP_FIXED: usize = 0x10;
const MAP_ANONYMOUS: usize = 0x20;

const EBADF: isize = -9;
const ENOMEM: isize = -12;
const EINVAL: isize = -22;

fn root() -> usize {
    sched::task(sched::current()).1
}

/// Give back the page at `va`, if it is mapped: its frame goes back to
/// the free list and the CPU forgets the old translation.
fn unmap(root: usize, va: usize) {
    if let Some(pte) = paging::walk(root, va, false) {
        let leaf = paging::leaf(root, va).expect("walk found it");
        *leaf = 0;
        paging::flush(va);
        frame::free(paging::pte_address(pte));
    }
}

/// brk(addr): move the end of the brk area to `addr` and return the
/// new end; with an address it cannot use (0, the usual first call),
/// return the end as it is. musl's malloc asks this way first.
pub fn brk(addr: usize) -> isize {
    let (start, end) = process::with(|p| (p.brk_start, p.brk));
    if addr < start || addr >= MMAP_TOP {
        return end as isize;
    }
    let root = root();
    let (old, new) =
        (end.next_multiple_of(FRAME), addr.next_multiple_of(FRAME));
    if new > old {
        // Grow, but only into free pages (mmap may have taken some).
        if (old..new).step_by(FRAME).any(|p| space::is_mapped(root, p)) {
            return end as isize;
        }
        for page in (old..new).step_by(FRAME) {
            space::map_new(root, page, R | W);
        }
    }
    for page in (new..old).step_by(FRAME) {
        unmap(root, page); // shrink
    }
    process::with(|p| p.brk = addr);
    addr as isize
}

/// mmap(addr, len, prot, flags, fd, offset): `len` bytes of fresh
/// pages; with an open file (no MAP_ANONYMOUS), a private copy of
/// its bytes from `offset`. Returns the address of the first page.
pub fn mmap(
    addr: usize,
    len: usize,
    prot: usize,
    flags: usize,
    fd: usize,
    offset: usize,
) -> isize {
    let pages = len.div_ceil(FRAME);
    if len == 0 || pages > (MMAP_TOP - space::START) / FRAME {
        return EINVAL;
    }
    let root = root();
    let start = if flags & MAP_FIXED != 0 {
        // "Exactly here": whatever was there goes first.
        if !addr.is_multiple_of(FRAME) || addr < space::START {
            return EINVAL;
        }
        if addr + pages * FRAME > STACK_TOP {
            return EINVAL;
        }
        for page in (addr..addr + pages * FRAME).step_by(FRAME) {
            unmap(root, page);
        }
        addr
    } else {
        match find_free(root, pages) {
            Some(start) => start,
            None => return ENOMEM,
        }
    };
    // Readable and writable whatever `prot` says (mprotect below).
    let bits = if prot & PROT_EXEC != 0 {
        R | W | X
    } else {
        R | W
    };
    let file = if flags & MAP_ANONYMOUS == 0 {
        match crate::open::inode_of(fd) {
            Some(inode) => Some(inode),
            None => return EBADF,
        }
    } else {
        None
    };
    for i in 0..pages {
        let f = space::map_new(root, start + i * FRAME, bits);
        if let Some(inode) = file {
            // SAFETY: `f` is the fresh frame just mapped, a whole page
            // of RAM at its own address, and only this code uses it.
            let page = unsafe { &mut *(f as *mut [u8; FRAME]) };
            let _ = files::read(inode, offset + i * FRAME, page);
        }
    }
    start as isize
}

/// The highest run of `pages` unmapped pages below MMAP_TOP and above
/// the brk area.
fn find_free(root: usize, pages: usize) -> Option<usize> {
    let floor = process::with(|p| p.brk).next_multiple_of(FRAME) + FRAME;
    let mut top = MMAP_TOP;
    'search: while top >= floor + pages * FRAME {
        let start = top - pages * FRAME;
        // From the top of the run down: the first mapped page found
        // means the run must end below it.
        for page in (start..top).step_by(FRAME).rev() {
            if space::is_mapped(root, page) {
                top = page;
                continue 'search;
            }
        }
        return Some(start);
    }
    None
}

/// munmap(addr, len): give the pages back.
pub fn munmap(addr: usize, len: usize) -> isize {
    if !addr.is_multiple_of(FRAME) || addr < space::START {
        return EINVAL;
    }
    let Some(end) = addr.checked_add(len).filter(|&e| e <= STACK_TOP) else {
        return EINVAL;
    };
    let root = root();
    for page in (addr..end).step_by(FRAME) {
        unmap(root, page);
    }
    0
}

/// mprotect(addr, len, prot): a stub. Linux would change the pages'
/// permissions (musl makes some of busybox's data read-only once it has
/// fixed it up); dunlin says yes and leaves them as they are.
pub fn mprotect() -> isize {
    0
}
