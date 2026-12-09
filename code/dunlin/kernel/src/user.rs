//! User mode: a program runs in U-mode, in a page table of its own.
//! It can touch only pages with the U bit; for everything else it asks
//! the kernel with `ecall` (syscall.rs).

use crate::frame::{self, FRAME};
use crate::paging::{self, R, U, V, W, X};
use crate::trap::{self, SPP, TrapFrame};
use crate::{csr, println, process, sched};

/// Where a program's pages go: its code at 0x4000_0000, its stack
/// below 0x4010_0000. Both are in the root table's entry 1, the 1 GiB
/// from 0x4000_0000 that the kernel does not use.
pub const CODE: usize = 0x4000_0000;
pub const STACK_TOP: usize = 0x4010_0000;
const STACK_PAGES: usize = 2;

/// sstatus bit 5, SPIE: interrupts on after `sret`.
const SPIE: usize = 1 << 5;

// The .user section (linker.ld): every user program's code and text.
unsafe extern "C" {
    static user_start: u8;
    static user_end: u8;
}

/// Make a task that runs `program` (from programs.rs) in U-mode.
pub fn spawn(name: &'static str, program: extern "C" fn() -> !) -> usize {
    // SAFETY (both): we take the symbols' addresses only.
    let start = unsafe { &user_start } as *const u8 as usize;
    let end = unsafe { &user_end } as *const u8 as usize;
    let root = new_table();
    // Copy the whole .user section into fresh frames at CODE: the
    // program may read and run them, not write them.
    for offset in (0..end - start).step_by(FRAME) {
        let f = frame::alloc().expect("no frame for user code");
        // SAFETY: `f` is a new frame; the section is FRAME-aligned
        // (linker.ld), so each page of it is whole and readable.
        unsafe {
            core::ptr::copy_nonoverlapping(
                (start + offset) as *const u8,
                f as *mut u8,
                FRAME,
            )
        };
        paging::map(root, CODE + offset, f, R | X | U);
    }
    for page in 1..=STACK_PAGES {
        let f = frame::alloc().expect("no frame for a user stack");
        paging::map(root, STACK_TOP - page * FRAME, f, R | W | U);
    }
    // The program starts at the same distance from CODE as `program`
    // is from the start of the section.
    let pc = CODE + (program as usize - start);
    sched::spawn_user(name, root, pc)
}

/// A new page table holding only the kernel's mappings, all with U = 0.
pub fn new_table() -> usize {
    let root = frame::alloc().expect("no frame for a page table");
    let kernel = paging::root();
    // SAFETY: both are page-table frames, mapped at their own address.
    let (new, old) = unsafe {
        (
            &mut *(root as *mut [usize; 512]),
            &*(kernel as *const [usize; 512]),
        )
    };
    // The kernel's root entries (0: devices, 2: RAM, 128: the heap)
    // point at its level-1 tables, which the copies now share. Entry 1
    // stays the program's alone.
    new.copy_from_slice(old);
    assert!(new[1] == 0, "the kernel uses the program's gigabyte");
    root
}

/// A user task's first instructions, in S-mode: enter U-mode as if
/// returning from a trap that never happened.
pub fn enter() {
    let (_, _, pc, stack_top) = sched::task(sched::current());
    trap::interrupts_off(); // until sret: nothing may touch sepc now
    let mut frame = TrapFrame {
        regs: [0; 32], // the program starts with every register 0
        sepc: pc,      // sret jumps here
        // SPP = 0: sret goes to U-mode. SPIE = 1: interrupts on there.
        sstatus: csr::read!("sstatus") & !SPP | SPIE,
    };
    frame.regs[2] = STACK_TOP; // sp: the program's own stack
    let at = stack_top - size_of::<TrapFrame>();
    // SAFETY: `at` is the top of this task's own kernel stack, where a
    // trap from U-mode puts its frame; trap_return loads it, sets
    // sscratch to stack_top and runs sret.
    unsafe {
        (at as *mut TrapFrame).write(frame);
        core::arch::asm!(
            "mv sp, {at}",
            "j {back}",
            at = in(reg) at,
            back = sym trap::trap_return,
            options(noreturn)
        );
    }
}

/// Chapter 7: a process's first instructions, in S-mode. Its trap
/// frame is already at the top of its stack (sched::spawn_frame):
/// return to U-mode with it.
pub fn resume() {
    let (_, _, _, stack_top) = sched::task(sched::current());
    trap::interrupts_off(); // until sret: nothing may touch sepc now
    let at = stack_top - size_of::<TrapFrame>();
    // SAFETY: `at` holds the frame spawn_frame wrote; trap_return loads
    // it, sets sscratch to stack_top and runs sret.
    unsafe {
        core::arch::asm!(
            "mv sp, {at}",
            "j {back}",
            at = in(reg) at,
            back = sym trap::trap_return,
            options(noreturn)
        );
    }
}

/// A program broke a rule: say so and end its task. The kernel and the
/// other tasks go on.
pub fn kill(what: &str, code: usize, sepc: usize, stval: usize) -> ! {
    let id = sched::current();
    let (name, ..) = sched::task(id);
    println!("user: task {id} ({name}) killed: {what} (scause {code})");
    println!("  sepc  = {sepc:#x}  stval = {stval:#x}");
    if process::current().is_some() {
        process::exit(-1); // chapter 7: its parent learns of it in wait
    }
    sched::exit()
}

/// The frame behind the program's page at `va`, if the page is there,
/// marked U, and allows `need` (R or W).
pub fn user_frame(root: usize, va: usize, need: usize) -> Option<usize> {
    let pte = paging::walk(root, va, false)?;
    let want = V | U | need;
    (pte & want == want).then(|| paging::pte_address(pte))
}

/// Hand the `len` bytes at the program's address `va` to `use_bytes`,
/// a page's worth at a time, through the kernel's own mapping of RAM.
/// Every page is checked first, so either all of them are the
/// program's to read, or nothing is used and the answer is Err.
pub fn read(va: usize, len: usize, use_bytes: fn(&[u8])) -> Result<(), ()> {
    let (_, root, ..) = sched::task(sched::current());
    let end = va.checked_add(len).ok_or(())?;
    // Sv39 user addresses are below 2^38; walk() looks at bits 38-12
    // only, so anything higher must not reach it.
    if end > 1 << 38 {
        return Err(());
    }
    let mut page = va & !(FRAME - 1);
    while page < end {
        user_frame(root, page, R).ok_or(())?;
        page += FRAME;
    }
    let mut at = va;
    while at < end {
        let frame = user_frame(root, at, R).ok_or(())?;
        let offset = at & (FRAME - 1);
        let n = (FRAME - offset).min(end - at);
        // SAFETY: the frame is the program's page (just checked), and
        // RAM is mapped at its own address in every page table.
        let bytes = unsafe {
            core::slice::from_raw_parts((frame + offset) as *const u8, n)
        };
        use_bytes(bytes);
        at += n;
    }
    Ok(())
}

/// Print where a task's program lives, for the chapter's first run.
pub fn show(id: usize) {
    let (name, root, ..) = sched::task(id);
    println!("user: task {id} ({name}): page table at {root:#x}");
    for (va, what) in [(CODE, "code"), (STACK_TOP - FRAME, "stack")] {
        let pte = paging::walk(root, va, false).expect("not mapped");
        println!(
            "  {va:#x} -> frame {:#x}, pte {pte:#x} ({what})",
            paging::pte_address(pte)
        );
    }
}
