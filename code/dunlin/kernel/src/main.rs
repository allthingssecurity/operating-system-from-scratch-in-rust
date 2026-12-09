//! dunlin, chapter 6: user mode and system calls. A user program runs
//! in U-mode in a page table of its own, where the kernel's pages have
//! U = 0; it asks the kernel for things with `ecall`, and a program
//! that breaks a rule is killed while the others go on. (Chapter 5's
//! tasks, chapter 4's memory and chapter 3's traps are underneath.)

#![no_std] // nothing runs below us, so there is no standard library
#![no_main] // and nobody to call `main`: the firmware jumps to `_start`

extern crate alloc; // Box, Vec and String, on top of our heap

mod csr;
mod demos;
mod dtb;
mod finisher;
mod frame;
mod heap;
mod keyboard;
mod lock;
mod memory;
mod paging;
mod panic;
mod plic;
mod print;
mod programs;
mod sbi;
mod sched;
mod selftest;
mod syscall;
mod task;
mod timer;
mod trace;
mod trap;
mod uart;
mod user;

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
    if cfg!(feature = "trap-cost") {
        trap::measure(1_000_000);
        finisher::exit(0);
    }
    sched::init(); // from here on, this code is task 0, "main"
    timer::start();
    Uart::new(UART0).enable_receive_interrupt();
    plic::enable(plic::UART0_IRQ);
    trap::enable_interrupts();
    if cfg!(feature = "selftest") {
        selftest::run();
    }
    if cfg!(feature = "demo-one-thing") {
        demos::one_thing();
    } else if cfg!(feature = "demo-ab") {
        demos::ab();
    } else if cfg!(feature = "demo-hog") {
        demos::hog(cfg!(feature = "preempt"));
    } else if cfg!(feature = "fairness") {
        demos::fairness();
    } else if cfg!(feature = "switch-cost") {
        demos::switch_cost();
    } else if cfg!(feature = "demo-race") {
        demos::race();
    } else if cfg!(feature = "demo-deadlock") {
        demos::deadlock();
    } else if cfg!(feature = "primes-and-keys") {
        demos::primes_and_keys();
    } else if cfg!(feature = "demo-kernel-bug") {
        demos::kernel_bug();
    } else if cfg!(feature = "demo-irq-off") {
        demos::irq_off();
    } else if cfg!(feature = "demo-protect") {
        demos::protect();
    } else if cfg!(feature = "demo-bad-pointer") {
        demos::bad_pointer();
    } else if cfg!(feature = "syscall-cost") {
        demos::syscall_cost();
    } else {
        demos::hello_user();
    }
    finisher::exit(0)
}

/// Store kmain's first instruction back where it is: a store to our
/// own code, which changes nothing if it is allowed.
fn write_to_code() {
    let code = kmain as *const () as *mut u32;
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
