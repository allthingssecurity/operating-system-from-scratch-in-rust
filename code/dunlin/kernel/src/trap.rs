//! Traps: when an interrupt or an exception arrives, the CPU jumps to
//! `trap_entry`, which saves every register, calls `trap_handler`,
//! puts the registers back and returns with `sret`.

use crate::{csr, net_card, plic, println, syscall, timer, user, virtio};
use core::arch::global_asm;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// The registers of the interrupted code, as `trap_entry` saved them
/// on the stack: x0 to x31 by number (x0 is always 0), then sepc and
/// sstatus.
#[repr(C)]
pub struct TrapFrame {
    pub regs: [usize; 32],
    pub sepc: usize,
    pub sstatus: usize, // its SPP bit: did the trap come from U-mode?
}

/// sstatus bit 8, SPP: the mode a trap came from, 1 = S, 0 = U.
pub const SPP: usize = 1 << 8;

global_asm!(
    ".section .text",
    ".globl trap_entry",
    ".align 2", // stvec's low two bits are its mode: the address ends in 00
    "trap_entry:",
    // From U-mode, sp is the program's and sscratch holds this task's
    // kernel stack. From S-mode, sscratch is 0. Swap the two:
    "    csrrw sp, sscratch, sp",
    "    bnez sp, 1f", // not 0: we came from U-mode, sp is ours now
    "    csrr sp, sscratch", // 0: from S-mode; take our sp back
    "1:  addi sp, sp, -272", // room for one TrapFrame on our stack
    // Save x1 and x3..x31 at regs[n]; x2 is sp itself, saved below.
    "    .irp n, 1,3,4,5,6,7,8,9,10,11,12,13,14,15,16,\
     17,18,19,20,21,22,23,24,25,26,27,28,29,30,31",
    "    sd x\\n, \\n*8(sp)",
    "    .endr",
    "    csrrw t0, sscratch, zero", // t0: sp before the trap; sscratch: 0
    "    sd t0, 2*8(sp)",
    "    csrr t0, sepc", // where the interrupted code was
    "    sd t0, 32*8(sp)",
    "    csrr t0, sstatus", // SPP says from which mode
    "    sd t0, 33*8(sp)",
    "    mv a0, sp", // trap_handler(frame: &mut TrapFrame)
    "    call trap_handler",
    ".globl trap_return",
    "trap_return:",        // sp = a TrapFrame to go back to
    "    ld t0, 32*8(sp)", // the handler may have moved sepc on
    "    csrw sepc, t0",
    "    ld t0, 33*8(sp)", // SPP and SPIE as this trap found them
    "    csrw sstatus, t0",
    "    andi t0, t0, 0x100", // SPP: going back to S-mode?
    "    bnez t0, 2f",
    "    addi t0, sp, 272", // to U-mode: the next trap from there
    "    csrw sscratch, t0", // finds this kernel stack, empty again
    "2:",
    "    .irp n, 1,3,4,5,6,7,8,9,10,11,12,13,14,15,16,\
     17,18,19,20,21,22,23,24,25,26,27,28,29,30,31",
    "    ld x\\n, \\n*8(sp)",
    "    .endr",
    "    ld sp, 2*8(sp)", // last: the interrupted code's own sp
    "    sret",           // to sepc, in the mode SPP names
);

unsafe extern "C" {
    fn trap_entry();
    /// The second half of `trap_entry`: go back to the frame at `sp`.
    pub fn trap_return();
}

/// Point stvec at `trap_entry`: from now on every trap comes to us.
pub fn init() {
    // Mode 0 ("direct") in the low two bits: every trap goes to the
    // one address. `.align 2` made those bits 0.
    csr::write!("stvec", trap_entry as *const () as usize); // SAFETY: above
    println!("traps: stvec = {:#x} (trap_entry)", csr::read!("stvec"));
}

/// Let interrupts in: sstatus bit 1, SIE.
pub fn enable_interrupts() {
    csr::set!("sstatus", 1 << 1); // SAFETY: stvec is set (init)
}

/// Keep interrupts out, and say whether they were let in before.
pub fn interrupts_off() -> bool {
    let old: usize;
    // SAFETY: csrrci clears sstatus.SIE and reads the old value in one
    // instruction, so no interrupt can slip in between the two.
    unsafe { core::arch::asm!("csrrci {}, sstatus, 2", out(reg) old) };
    old & 1 << 1 != 0
}

/// Put the switch back as `interrupts_off` found it.
pub fn restore_interrupts(were_on: bool) {
    if were_on {
        enable_interrupts();
    }
}

/// scause's top bit: 1 for an interrupt, 0 for an exception.
const INTERRUPT: usize = 1 << 63;

static BREAKPOINTS: AtomicU64 = AtomicU64::new(0);

#[unsafe(no_mangle)]
extern "C" fn trap_handler(frame: &mut TrapFrame) {
    let scause = csr::read!("scause");
    let code = scause & !INTERRUPT;
    if scause & INTERRUPT != 0 {
        match code {
            5 => timer::on_tick(),
            9 => external(),
            _ => panic!("unexpected interrupt {code}"),
        }
    } else if code == 8 {
        // ecall from U-mode: a system call. sepc is the ecall itself;
        // go on after it (4 bytes), with the answer in a0.
        frame.sepc += 4;
        frame.regs[10] = syscall::dispatch(frame) as usize;
    } else if frame.sstatus & SPP == 0 {
        // Any other exception in a user program: it dies, we go on.
        let name = exception_name(code);
        user::kill(name, code, frame.sepc, csr::read!("stval"));
    } else if code == 3 {
        // ebreak: count it and go on after it.
        BREAKPOINTS.store(BREAKPOINTS.load(Relaxed) + 1, Relaxed);
        frame.sepc += instruction_length(frame.sepc);
    } else {
        report(frame, code);
        panic!("unhandled exception");
    }
}

/// Instructions are 4 bytes, or 2 for a compressed one; the low two
/// bits of the first half say which (11 = 4 bytes).
fn instruction_length(pc: usize) -> usize {
    // SAFETY: pc is the address of an instruction that just ran, in our
    // own code, so reading its first two bytes is fine.
    let half = unsafe { (pc as *const u16).read() };
    if half & 0b11 == 0b11 { 4 } else { 2 }
}

pub fn breakpoints() -> u64 {
    BREAKPOINTS.load(Relaxed)
}

/// A device interrupt: ask the PLIC which device, serve it, say done.
fn external() {
    let source = plic::claim();
    match source {
        0 => {} // nothing waiting after all
        plic::UART0_IRQ => crate::keyboard::on_interrupt(),
        s if s == virtio::irq() => virtio::on_interrupt(), // chapter 8
        s if s == net_card::irq() => net_card::on_interrupt(), // ch. 10
        _ => println!("interrupt from unknown source {source}"),
    }
    if source != 0 {
        plic::complete(source);
    }
}

/// Exception names for scause codes 0 to 7 (privileged spec, scause).
const EXCEPTIONS: [&str; 8] = [
    "instruction address misaligned",
    "instruction access fault",
    "illegal instruction",
    "breakpoint",
    "load address misaligned",
    "load access fault",
    "store address misaligned",
    "store access fault",
];

fn exception_name(code: usize) -> &'static str {
    match code {
        0..=7 => EXCEPTIONS[code],
        12 => "instruction page fault", // chapter 4: paging's faults
        13 => "load page fault",
        15 => "store page fault",
        _ => "unknown exception",
    }
}

/// Say what went wrong, where, and with which address or instruction.
fn report(frame: &TrapFrame, code: usize) {
    let name = exception_name(code);
    let stval = csr::read!("stval");
    println!("exception: {name} (scause {code})");
    println!("  sepc  = {:#x}  the instruction", frame.sepc);
    println!("  stval = {stval:#x}  the address or the bits it used");
}

/// The cost of a trap that does nothing: `n` ebreaks in a row, timed
/// with the `time` CSR, against `n` calls of an empty function.
pub fn measure(n: u64) {
    let t0 = timer::now();
    for _ in 0..n {
        // SAFETY: ebreak traps to trap_handler, which steps over it.
        unsafe { core::arch::asm!("ebreak") };
    }
    let t1 = timer::now();
    for _ in 0..n {
        core::hint::black_box(nothing)();
    }
    let t2 = timer::now();
    println!("trap cost: {n} ebreak traps took {} time counts", t1 - t0);
    println!("trap cost: {n} empty calls took {} time counts", t2 - t1);
}

#[inline(never)]
fn nothing() {}
