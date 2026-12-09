//! dunlin, chapter 3: reacts. A timer interrupt prints a tick every
//! second, a key press arrives as an interrupt and is printed back, and
//! a fault is reported with what, where and which address.

#![no_std] // nothing runs below us, so there is no standard library
#![no_main] // and nobody to call `main`: the firmware jumps to `_start`

mod csr;
mod finisher;
mod keyboard;
mod panic;
mod plic;
mod print;
mod sbi;
mod selftest;
mod timer;
mod trap;
mod uart;

use core::arch::global_asm;
use uart::{UART0, Uart};

// Our first instructions. The firmware jumps here (linker.ld puts
// `.text.entry` at 0x8020_0000) with the stack pointer still in its own
// memory, so we point it at our stack before any Rust code runs.
global_asm!(
    ".section .text.entry",
    ".globl _start",
    "_start:",
    "    la sp, stack_top", // sp = the top of our 16 KiB stack
    "    call kmain",       // run Rust code; kmain never returns
);

#[unsafe(no_mangle)]
extern "C" fn kmain() -> ! {
    println!("dunlin {}", env!("CARGO_PKG_VERSION"));
    let lsr = Uart::new(UART0).line_status();
    println!("uart: ns16550a at {UART0:#x}, line status {lsr:#04x}");
    trap::init();
    if cfg!(feature = "demo-bad-instruction") {
        // SAFETY: none, on purpose: `unimp` is an instruction the
        // RISC-V specification promises will never be valid.
        unsafe { core::arch::asm!("unimp") };
    }
    if cfg!(feature = "demo-bad-access") {
        // SAFETY: none, on purpose: 0x8000_0000 is the firmware's
        // memory, which the firmware keeps from supervisor mode.
        let x = unsafe { (0x8000_0000 as *const u64).read_volatile() };
        println!("read {x:#x}"); // never printed
    }
    if cfg!(feature = "demo-bug") {
        show_line_status(lsr);
    }
    if cfg!(feature = "selftest") {
        selftest::run();
    }
    if cfg!(feature = "trap-cost") {
        trap::measure(1_000_000);
        finisher::exit(0);
    }
    timer::start();
    Uart::new(UART0).enable_receive_interrupt();
    plic::enable(plic::UART0_IRQ);
    trap::enable_interrupts();
    println!("interrupts on: a tick every second; type a few keys");
    while timer::ticks() < 5 {
        // SAFETY: wfi only pauses the CPU until an interrupt is pending.
        unsafe { core::arch::asm!("wfi") }; // sleep until an interrupt
    }
    println!("5 ticks, stopping");
    finisher::exit(0)
}

/// Names of the line status register's eight bits, bit 0 first
/// (NS16550A data sheet).
const LSR_BITS: [&str; 8] = [
    "data ready",
    "overrun",
    "parity error",
    "framing error",
    "break",
    "transmit register empty",
    "transmitter empty",
    "error in fifo",
];

/// Print the name of every bit that is set in `lsr`. The bug: `..=`
/// also visits bit 8, which does not exist. (Clippy points at this
/// loop; we silence it because the bug is the point.)
#[allow(clippy::needless_range_loop)]
fn show_line_status(lsr: u8) {
    for bit in 0..=LSR_BITS.len() {
        let name = LSR_BITS[bit];
        if lsr >> bit & 1 == 1 {
            println!("  bit {bit}: {name}");
        }
    }
}
