//! Paging with Sv39: a three-level page table that turns every
//! virtual address into a physical one and says what may be done
//! there (RISC-V privileged spec, "Sv39").

use crate::frame::{self, FRAME};
use crate::{csr, println};
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// The bits of a page-table entry (privileged spec, Sv39 PTE).
pub const V: usize = 1 << 0; // valid: this entry means something
pub const R: usize = 1 << 1; // may be read
pub const W: usize = 1 << 2; // may be written
pub const X: usize = 1 << 3; // may be run as instructions
pub const U: usize = 1 << 4; // user: U-mode may use it; S-mode may not
pub const G: usize = 1 << 5; // global: the same in every address space
pub const A: usize = 1 << 6; // accessed: set by us, so no fault for it
pub const D: usize = 1 << 7; // dirty (written): set by us, likewise

/// satp's MODE field (bits 63-60): 8 means Sv39.
const SV39: usize = 8 << 60;

/// The physical address of the root table, once `enable` has run.
static ROOT: AtomicUsize = AtomicUsize::new(0);

/// A page table: one frame of 512 entries, 8 bytes each.
type Table = [usize; 512];

/// The 9 bits of `va` that index the table at `level` (2 = root).
pub fn vpn(va: usize, level: usize) -> usize {
    (va >> (12 + 9 * level)) & 0x1ff
}

/// The frame a PTE points at: its PPN (bits 53-10) times 4096.
pub fn pte_address(pte: usize) -> usize {
    (pte >> 10 & ((1 << 44) - 1)) << 12
}

fn table(addr: usize) -> &'static mut Table {
    // SAFETY: page tables are frames we allocated for nothing else,
    // and RAM is mapped at its own address, so `addr` works with
    // paging on or off.
    unsafe { &mut *(addr as *mut Table) }
}

/// Map the page at `va` to the frame at `pa` with `flags` (R, W, X),
/// in the table rooted at `root`, making middle tables as needed.
pub fn map(root: usize, va: usize, pa: usize, flags: usize) {
    let mut t = table(root);
    for level in [2, 1] {
        let pte = &mut t[vpn(va, level)];
        if *pte & V == 0 {
            let next = frame::alloc().expect("no frame for a page table");
            *pte = (next >> 12) << 10 | V; // R = W = X = 0: a pointer
        }
        t = table(pte_address(*pte));
    }
    let leaf = &mut t[vpn(va, 0)];
    assert!(*leaf & V == 0, "{va:#x} is already mapped");
    // The kernel's pages are in every page table: global. A user page
    // belongs to one program's table only, so it must not be.
    let g = if flags & U == 0 { G } else { 0 };
    *leaf = (pa >> 12) << 10 | flags | A | D | g | V;
}

/// Map every page of `start..end` to the same address.
pub fn map_range(root: usize, start: usize, end: usize, flags: usize) {
    for page in (start..end).step_by(FRAME) {
        map(root, page, page, flags);
    }
}

/// Follow `va` through the tables like the CPU does. Returns the leaf
/// PTE, or None if some level has no valid entry. With `show`, print
/// each step.
pub fn walk(root: usize, va: usize, show: bool) -> Option<usize> {
    let mut t = root;
    for level in [2, 1, 0] {
        let i = vpn(va, level);
        let pte = table(t)[i];
        if show {
            println!("  level {level}: table {t:#x} [{i:3}] = {pte:#018x}");
        }
        if pte & V == 0 {
            return None;
        }
        if pte & (R | W | X) != 0 {
            return Some(pte); // a leaf
        }
        t = pte_address(pte);
    }
    None
}

/// The root of the kernel's own page table.
pub fn root() -> usize {
    ROOT.load(Relaxed)
}

/// Turn paging on with the table at `root`.
pub fn enable(root: usize) {
    ROOT.store(root, Relaxed);
    // Privileged spec, satp: MODE in bits 63-60, the root's PPN below.
    csr::write!("satp", SV39 | root >> 12); // SAFETY: see below
    // The CPU may still hold translations from before: drop them all.
    // SAFETY: the table maps every address dunlin uses, at the same
    // address, so the next instruction is found where it was.
    unsafe { core::arch::asm!("sfence.vma zero, zero") };
}

/// Switch to the page table at `root` (the kernel's or a program's).
pub fn switch_to(root: usize) {
    csr::write!("satp", SV39 | root >> 12); // SAFETY: as in `enable`
    // SAFETY: every page table maps the kernel at the same addresses
    // (`user::new_table` copies them), so the next instruction is
    // found where it was; the fence drops the old table's translations.
    unsafe { core::arch::asm!("sfence.vma zero, zero") };
}

/// Forget any saved translation of `va` after its entry changed.
pub fn flush(va: usize) {
    // SAFETY: sfence.vma only drops saved translations.
    unsafe { core::arch::asm!("sfence.vma {}, zero", in(reg) va) };
}

/// Chapter 11: the leaf entry for `va`, to clear it (munmap), or None
/// if no leaf is there.
pub fn leaf(root: usize, va: usize) -> Option<&'static mut usize> {
    let mut t = table(root);
    for level in [2, 1] {
        let pte = t[vpn(va, level)];
        if pte & V == 0 || pte & (R | W | X) != 0 {
            return None; // nothing there, or a bigger page than ours
        }
        t = table(pte_address(pte));
    }
    let leaf = &mut t[vpn(va, 0)];
    (*leaf & V != 0).then_some(leaf)
}
