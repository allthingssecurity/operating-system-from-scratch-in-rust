//! The user programs. They are compiled with the kernel but live in a
//! section of their own, `.user` (linker.ld), which the kernel copies
//! into each program's pages at 0x4000_0000. A program may use nothing
//! outside that section: no kernel function and no constant of the
//! kernel's. Anything else it needs, it asks for with `ecall`.

// `core::hint::spin_loop()` in a loop would be a call into the
// kernel's code; a bare `loop {}` stays inside the program.
#![allow(clippy::empty_loop)]

use crate::syscall::{EXIT, GETPID, SCHED_YIELD, WRITE};
use crate::user::STACK_TOP;
use core::arch::asm;

/// One system call: number in a7, arguments in a0 to a2, answer in a0.
/// `inline(always)`, so the ecall lands inside each program, in .user.
#[inline(always)]
fn syscall(n: usize, a0: usize, a1: usize, a2: usize) -> isize {
    let answer: isize;
    // SAFETY: ecall traps to the kernel, which changes only a0 and
    // returns to the next instruction (or never, for exit).
    unsafe {
        asm!(
            "ecall",
            inlateout("a0") a0 => answer,
            in("a1") a1,
            in("a2") a2,
            in("a7") n,
            options(nostack)
        )
    };
    answer
}

#[inline(always)]
fn write<const N: usize>(text: &[u8; N]) -> isize {
    syscall(WRITE, 1, text as *const _ as usize, N)
}

#[inline(always)]
fn exit(code: usize) -> ! {
    syscall(EXIT, code, 0, 0);
    loop {} // exit does not come back; this is for the compiler
}

/// Text a program prints: a constant inside the .user section.
macro_rules! text {
    ($name:ident = $s:literal) => {
        #[unsafe(link_section = ".user.rodata")]
        static $name: [u8; $s.len()] = *$s;
    };
}

text!(HELLO = b"hello from user mode\n");
text!(BYE = b"bye\n");

/// Say hello, ask who we are, give up the CPU once, say bye.
#[unsafe(link_section = ".user.text")]
pub extern "C" fn hello() -> ! {
    write(&HELLO);
    syscall(GETPID, 0, 0, 0);
    syscall(SCHED_YIELD, 0, 0, 0);
    write(&BYE);
    exit(0)
}

text!(WILD = b"wild: writing to the kernel at 0x80200000\n");

/// Store to the kernel's first instruction: a page with U = 0.
#[unsafe(link_section = ".user.text")]
pub extern "C" fn wild() -> ! {
    write(&WILD);
    // SAFETY: none, on purpose: this page is the kernel's.
    unsafe { *(0x8020_0000 as *mut u64) = 0 };
    exit(0)
}

text!(CSR = b"csr: turning interrupts off, then looping\n");

/// Chapter 5's worst bug: interrupts off, then a loop.
#[unsafe(link_section = ".user.text")]
pub extern "C" fn csr() -> ! {
    write(&CSR);
    // SAFETY: none, on purpose: sstatus is a supervisor CSR.
    unsafe { asm!("csrci sstatus, 2") };
    loop {}
}

text!(SPIN = b"spin: looping forever\n");

/// A loop that never ends and never asks the kernel for anything.
#[unsafe(link_section = ".user.text")]
pub extern "C" fn spin() -> ! {
    write(&SPIN);
    loop {}
}

text!(STEADY = b"steady: still running\n");

/// Print a line, give up the CPU, three times.
#[unsafe(link_section = ".user.text")]
pub extern "C" fn steady() -> ! {
    let mut i = 0;
    while i < 3 {
        write(&STEADY);
        syscall(SCHED_YIELD, 0, 0, 0);
        i += 1;
    }
    exit(0)
}

text!(REFUSED = b"badptr: all four writes refused, still running\n");

/// Hand the kernel addresses that are not ours to read.
#[unsafe(link_section = ".user.text")]
pub extern "C" fn badptr() -> ! {
    let kernel = syscall(WRITE, 1, 0x8020_0000, 16); // the kernel's code
    let zero = syscall(WRITE, 1, 0, 16); // address 0: nothing there
    // 8 bytes at the top of our stack, then 8 past it, where no page is.
    let edge = syscall(WRITE, 1, STACK_TOP - 8, 16);
    // A good buffer, but 2 is not a place we can write to.
    let elsewhere = syscall(WRITE, 2, &REFUSED as *const _ as usize, 6);
    if kernel < 0 && zero < 0 && edge < 0 && elsewhere < 0 {
        write(&REFUSED);
    }
    exit(0)
}

/// How many getpid calls `bench` makes.
pub const BENCH_CALLS: usize = 1_000_000;

/// The cheapest system call, a million times, for its cost.
#[unsafe(link_section = ".user.text")]
pub extern "C" fn bench() -> ! {
    let mut i = 0;
    while i < BENCH_CALLS {
        syscall(GETPID, 0, 0, 0);
        i += 1;
    }
    exit(0)
}
