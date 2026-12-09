//! dunlin, chapter 4: owns its memory. It reads the RAM's size from the
//! device tree, hands out 4 KiB frames, turns on paging so that code
//! cannot be written, and has a heap, so `Box` and `Vec` work. As in
//! chapter 3, timer ticks and key presses arrive as interrupts.

#![no_std] // nothing runs below us, so there is no standard library
#![no_main] // and nobody to call `main`: the firmware jumps to `_start`

extern crate alloc; // Box, Vec and String, on top of our heap

mod csr;
mod dtb;
mod finisher;
mod frame;
mod heap;
mod keyboard;
mod memory;
mod paging;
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

/// The firmware starts us with the CPU's number in a0 and the device
/// tree's address in a1; `_start` leaves both alone, so they arrive
/// here as the first two arguments.
#[unsafe(no_mangle)]
extern "C" fn kmain(_cpu: usize, dtb: usize) -> ! {
    println!("dunlin {}", env!("CARGO_PKG_VERSION"));
    let lsr = Uart::new(UART0).line_status();
    println!("uart: ns16550a at {UART0:#x}, line status {lsr:#04x}");
    trap::init();
    if cfg!(feature = "demo-write-code") {
        write_to_code(); // paging is off: nothing stops it
    }
    memory::init(dtb);
    memory::show_walk(kmain as *const () as usize, "kmain");
    memory::show_heap();
    if cfg!(feature = "demo-write-code") {
        write_to_code(); // paging is on: a store page fault
    }
    if cfg!(feature = "mem-cost") {
        memory::measure();
        finisher::exit(0);
    }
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

/// Store kmain's first instruction back where it is: a store to our
/// own code, which changes nothing if it is allowed.
fn write_to_code() {
    // Round down to 4 bytes: a u32 access must be aligned, and kmain
    // need not start on a multiple of 4 (compressed instructions).
    let code = (kmain as *const () as usize & !3) as *mut u32;
    println!("demo: a store to kmain's code at {:#x}", code as usize);
    // SAFETY: none, on purpose: our code is not ours to write. (The
    // value is the one already there, so if the store works, the
    // instruction stays the same.)
    unsafe { code.write_volatile(code.read_volatile()) };
    println!("demo: the store went through");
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
