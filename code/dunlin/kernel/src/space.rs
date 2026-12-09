//! A process's address space: a page table whose root entry 1, the
//! gigabyte from 0x4000_0000 (chapter 6), holds the program's pages,
//! and whose other entries are the kernel's, shared by every table.
//! Here: map fresh pages, copy a whole space (fork), free one (exit),
//! and move bytes in and out of it.

use crate::frame::{self, FRAME};
use crate::paging::{self, R, U, V, W, X};
use crate::user;
use alloc::vec::Vec;

/// The program's gigabyte: root entry 1.
pub const START: usize = 0x4000_0000;
pub const END: usize = 0x8000_0000;

type Table = [usize; 512];

fn table(addr: usize) -> &'static mut Table {
    // SAFETY: page tables are frames we allocated for nothing else,
    // and RAM is mapped at its own address in every page table.
    unsafe { &mut *(addr as *mut Table) }
}

/// Every user page of the table at `root`: (its address, its PTE).
/// Walks root entry 1 and the two levels below it.
fn pages(root: usize) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let l1 = table(root)[1];
    if l1 & V == 0 {
        return found;
    }
    for (i, &l0) in table(paging::pte_address(l1)).iter().enumerate() {
        if l0 & V == 0 {
            continue;
        }
        for (j, &pte) in table(paging::pte_address(l0)).iter().enumerate() {
            if pte & V != 0 {
                found.push((START + (i << 21) + (j << 12), pte));
            }
        }
    }
    found
}

/// A fresh, zeroed page at `va` for the program; returns its frame.
pub fn map_new(root: usize, va: usize, flags: usize) -> usize {
    let f = frame::alloc().expect("no frame for a user page");
    paging::map(root, va, f, flags | U);
    f
}

/// Is the page at `va` mapped already?
pub fn is_mapped(root: usize, va: usize) -> bool {
    paging::walk(root, va, false).is_some()
}

/// fork: a new table with a copy of every user page of `root`, at the
/// same addresses with the same permissions. Returns the new root and
/// how many pages were copied.
pub fn copy(root: usize) -> (usize, usize) {
    let new = user::new_table();
    let pages = pages(root);
    for &(va, pte) in &pages {
        let f = map_new(new, va, pte & (R | W | X));
        // SAFETY: both frames are RAM, mapped at their own address;
        // `f` is new, so the two do not overlap.
        unsafe {
            core::ptr::copy_nonoverlapping(
                paging::pte_address(pte) as *const u8,
                f as *mut u8,
                FRAME,
            )
        };
    }
    (new, pages.len())
}

/// Give back every frame of the space: the pages, the tables below
/// root entry 1, and the root. Returns how many frames that was. The
/// table must not be in use (satp) any more.
pub fn free(root: usize) -> usize {
    let mut n = 0;
    let l1 = table(root)[1];
    if l1 & V != 0 {
        let middle = paging::pte_address(l1);
        for &l0 in table(middle).iter() {
            if l0 & V == 0 {
                continue;
            }
            let leaves = paging::pte_address(l0);
            for &pte in table(leaves).iter() {
                if pte & V != 0 {
                    frame::free(paging::pte_address(pte));
                    n += 1;
                }
            }
            frame::free(leaves);
            n += 1;
        }
        frame::free(middle);
        n += 1;
    }
    frame::free(root);
    n + 1
}

/// Copy `bytes` to the program's address `va`, which the kernel mapped
/// itself (the loader's stack): no checks.
pub fn write(root: usize, va: usize, bytes: &[u8]) {
    for (i, &b) in bytes.iter().enumerate() {
        let at = va + i;
        let pte = paging::walk(root, at, false).expect("not mapped");
        let pa = paging::pte_address(pte) + (at & (FRAME - 1));
        // SAFETY: a frame of this space, mapped at its own address.
        unsafe { (pa as *mut u8).write(b) };
    }
}

/// Copy `bytes` to the program's address `va` if every byte is in a
/// page the program may write (a pointer the program gave us).
pub fn write_user(root: usize, va: usize, bytes: &[u8]) -> Result<(), ()> {
    for (i, &b) in bytes.iter().enumerate() {
        let at = va.checked_add(i).filter(|&a| a < END).ok_or(())?;
        let f = user::user_frame(root, at, W).ok_or(())?;
        // SAFETY: the program's own writable page (just checked).
        unsafe { ((f + (at & (FRAME - 1))) as *mut u8).write(b) };
    }
    Ok(())
}

/// The byte at the program's address `va`, if the program may read it.
fn read_byte(root: usize, va: usize) -> Result<u8, ()> {
    if va >= END {
        return Err(());
    }
    let f = user::user_frame(root, va, R).ok_or(())?;
    // SAFETY: the program's own readable page (just checked).
    Ok(unsafe { ((f + (va & (FRAME - 1))) as *const u8).read() })
}

/// Chapter 8: `len` bytes from the program's address `va`, if the
/// program may read every one of them (the data of a write to a file).
pub fn read_user(root: usize, va: usize, len: usize) -> Result<Vec<u8>, ()> {
    let mut bytes = Vec::with_capacity(len);
    for i in 0..len {
        bytes.push(read_byte(root, va.checked_add(i).ok_or(())?)?);
    }
    Ok(bytes)
}

/// The 8-byte word at `va` (a pointer in an argv array).
pub fn read_word(root: usize, va: usize) -> Result<usize, ()> {
    let mut b = [0u8; 8];
    for (i, byte) in b.iter_mut().enumerate() {
        *byte = read_byte(root, va.checked_add(i).ok_or(())?)?;
    }
    Ok(usize::from_le_bytes(b))
}

/// The string at `va`, up to its 0 byte, at most `max` bytes long.
pub fn read_str(root: usize, va: usize, max: usize) -> Result<Vec<u8>, ()> {
    let mut s = Vec::new();
    for i in 0..max {
        match read_byte(root, va.checked_add(i).ok_or(())?)? {
            0 => return Ok(s),
            b => s.push(b),
        }
    }
    Err(()) // no 0 byte within `max`
}

/// Chapter 9: copy `len` bytes between the program's address `va`
/// and the kernel's `buf`, a page at a time: into `buf` if `need` is
/// R, out of it if W. Every page is checked first, so on Err nothing
/// was copied.
fn copy_bytes(
    root: usize,
    va: usize,
    buf: *mut u8,
    len: usize,
    need: usize,
) -> Result<(), ()> {
    let end = va.checked_add(len).filter(|&e| e <= END).ok_or(())?;
    let mut page = va & !(FRAME - 1);
    while page < end {
        user::user_frame(root, page, need).ok_or(())?;
        page += FRAME;
    }
    let mut done = 0;
    while done < len {
        let at = va + done;
        let f = user::user_frame(root, at, need).ok_or(())?;
        let offset = at & (FRAME - 1);
        let n = (FRAME - offset).min(len - done);
        let user = (f + offset) as *mut u8;
        // SAFETY: the program's own page (checked above), mapped at its
        // own address; `buf` is the kernel's: the two do not overlap.
        unsafe {
            let kernel = buf.add(done);
            if need == W {
                core::ptr::copy_nonoverlapping(kernel, user, n);
            } else {
                core::ptr::copy_nonoverlapping(user, kernel, n);
            }
        }
        done += n;
    }
    Ok(())
}

/// The program's bytes at `va`, into `buf`.
pub fn copy_in(root: usize, va: usize, buf: &mut [u8]) -> Result<(), ()> {
    copy_bytes(root, va, buf.as_mut_ptr(), buf.len(), R)
}

/// `buf`, into the program's bytes at `va`.
pub fn copy_out(root: usize, va: usize, buf: &[u8]) -> Result<(), ()> {
    copy_bytes(root, va, buf.as_ptr() as *mut u8, buf.len(), W)
}
