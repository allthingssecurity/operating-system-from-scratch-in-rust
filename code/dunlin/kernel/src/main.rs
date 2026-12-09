//! dunlin, chapter 1: the only program on the machine. It prints "hello"
//! on the console and switches the machine off.

#![no_std] // nothing runs below us, so there is no standard library
#![no_main] // and nobody to call `main`: the firmware jumps to `_start`

use core::arch::{asm, global_asm};
use core::panic::PanicInfo;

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

/// The console device of QEMU's `virt` machine (hw/riscv/virt.c): a byte
/// stored at this address appears in the terminal that runs QEMU.
const CONSOLE: *mut u8 = 0x1000_0000 as *mut u8;

#[unsafe(no_mangle)]
extern "C" fn kmain() -> ! {
    for &byte in b"hello\n" {
        // SAFETY: 0x1000_0000 is the console's data address on `virt`,
        // and the firmware has already set the device up, so a store
        // there sends one byte and changes nothing else.
        unsafe { CONSOLE.write_volatile(byte) };
    }
    shutdown()
}

/// Ask the firmware to switch the machine off; QEMU then exits.
fn shutdown() -> ! {
    // The firmware's System Reset service: "SRST" (0x5352_5354) in a7,
    // function 0 in a6, then a0 = 0 (shut down) and a1 = 0 (no reason).
    // SAFETY: `ecall` jumps into the firmware, which reads these four
    // registers, writes an answer to a0 and a1, and touches nothing of ours.
    unsafe {
        asm!(
            "ecall",
            in("a7") 0x5352_5354usize,
            in("a6") 0usize,
            inout("a0") 0usize => _,
            inout("a1") 0usize => _,
        );
    }
    loop {
        core::hint::spin_loop(); // not reached if the shutdown worked
    }
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    loop {
        core::hint::spin_loop(); // nowhere to report it yet: stop here
    }
}
