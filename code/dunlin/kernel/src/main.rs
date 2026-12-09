//! dunlin, chapter 10: a network card. QEMU's virtio-net card sends
//! and receives Ethernet frames; the smoltcp library turns them into
//! IP and TCP; sockets let user programs (a web server, a client) use
//! TCP through file descriptors. (Chapter 9's shell, chapter 8's disk,
//! chapter 7's processes and everything before are underneath.)

#![no_std] // nothing runs below us, so there is no standard library
#![no_main] // and nobody to call `main`: the firmware jumps to `_start`

extern crate alloc; // Box, Vec and String, on top of our heap

mod console;
mod csr;
mod demos;
mod dtb;
mod exec;
mod fd;
mod files;
mod finisher;
mod frame;
mod heap;
mod keyboard;
mod linux;
mod linux_mem;
mod lock;
mod memory;
mod net;
mod net_card;
mod open;
mod paging;
mod panic;
mod pipe;
mod plic;
mod print;
mod process;
mod programs;
mod sbi;
mod sched;
mod selftest;
mod space;
mod syscall;
mod sysfile;
mod sysnet;
mod task;
mod timer;
mod trace;
mod trap;
mod uart;
mod user;
mod virtio;

use core::arch::global_asm;
use frame::FRAME;
use uart::{UART0, Uart};

// Our first instructions. The firmware jumps here (linker.ld puts
// `.text.entry` at 0x8020_0000) with the stack pointer still in its own
// memory, so we point it at our stack before any Rust code runs.
global_asm!(
    ".section .text.entry",
    ".globl _start",
    "_start:",
    "    la sp, stack_top", // sp = the top of our 64 KiB stack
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
    // Chapter 8: the disk, and the filesystem on it.
    if let Some(irq) = virtio::init() {
        plic::enable(irq);
        if cfg!(feature = "disk-demo") {
            demos::disk_demo();
        } else if cfg!(feature = "disk-cost") {
            demos::disk_cost();
        }
        if let Err(e) = files::mount() {
            println!("fs: no dunlin filesystem on the disk: {e:?}");
        }
    }
    // Chapter 10: the network card, then TCP/IP on top of it.
    if let Some(irq) = net_card::init() {
        plic::enable(irq);
        if cfg!(feature = "frame-demo") {
            demos::frame_demo(); // one frame by hand, before TCP/IP
        }
        net::init();
        if cfg!(feature = "ping") {
            net::ping(3);
        }
    }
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
    } else if cfg!(feature = "hello-user") {
        demos::hello_user();
    } else {
        run_init(); // chapter 7: the first process, and the rest from it
    }
    finisher::exit(0)
}

/// Start the first process from the file /bin/init (or /bin/cost, for
/// the fork-cost feature), wait for it, and end the machine with its
/// exit code. Before and after: how many frames are free.
fn run_init() -> ! {
    let name = if cfg!(feature = "fork-cost") {
        "/bin/cost"
    } else {
        "/bin/init"
    };
    // User mode may read `time` (scounteren bit 1, TM): cost uses it.
    csr::set!("scounteren", 1 << 1); // SAFETY: a counter, read only
    let (free, heap) = (frame::free_count(), heap::mapped() / FRAME);
    println!("main: starting {name} as pid 1; {free} frames free");
    let task = process::start_first(name, &[name]);
    let code = process::wait_first(task);
    let (free2, heap2) = (frame::free_count(), heap::mapped() / FRAME);
    println!("main: {name} exited with code {code}");
    println!(
        "main: {free2} frames free; {} fewer, and the heap grew by {} pages",
        free - free2,
        heap2 - heap
    );
    finisher::exit(code as u16)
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
