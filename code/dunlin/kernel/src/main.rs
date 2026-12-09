//! dunlin, chapter 2: prints with `println!`, and when something goes
//! wrong it says what and where, then stops QEMU with a failure code.

#![no_std] // nothing runs below us, so there is no standard library
#![no_main] // and nobody to call `main`: the firmware jumps to `_start`

mod finisher;
mod panic;
mod print;
mod selftest;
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
    if cfg!(feature = "demo-bad-instruction") {
        // SAFETY: none, on purpose: `unimp` is an instruction the
        // RISC-V specification promises will never be valid.
        unsafe { core::arch::asm!("unimp") };
    }
    if cfg!(feature = "demo-bug") {
        show_line_status(lsr);
    }
    if cfg!(feature = "selftest") {
        selftest::run();
    }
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
