//! The timer: the `time` CSR counts up 10 million times a second, and
//! the firmware interrupts us when it passes a deadline we choose.

use crate::{csr, println, sbi};
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// `time` counts per second on QEMU's `virt` machine: the device tree's
/// `timebase-frequency` (10 MHz, so one count is 100 ns).
pub const TIMEBASE: u64 = 10_000_000;

/// sie bit 5, STIE: let timer interrupts in (privileged spec).
const STIE: usize = 1 << 5;

static TICKS: AtomicU64 = AtomicU64::new(0);
static DEADLINE: AtomicU64 = AtomicU64::new(0);

/// The `time` CSR: counts since the machine was switched on.
pub fn now() -> u64 {
    csr::read!("time") as u64
}

pub fn ticks() -> u64 {
    TICKS.load(Relaxed)
}

/// Ask for the first tick, one second from now.
pub fn start() {
    let first = now() + TIMEBASE;
    DEADLINE.store(first, Relaxed);
    sbi::set_timer(first);
    csr::set!("sie", STIE); // SAFETY: timer traps reach trap_handler
}

/// Called by the trap handler on each timer interrupt.
pub fn on_tick() {
    let t = now();
    let deadline = DEADLINE.load(Relaxed);
    let n = TICKS.load(Relaxed) + 1;
    TICKS.store(n, Relaxed);
    let (s, ms) = (t / TIMEBASE, t % TIMEBASE / 10_000);
    let late_us = (t - deadline) / 10; // one count is 0.1 us
    println!("tick {n} at time {t} ({s}.{ms:03} s), {late_us} us late");
    // The next deadline counts from the last one, not from now, so the
    // lateness of one tick does not push all the later ones back.
    DEADLINE.store(deadline + TIMEBASE, Relaxed);
    sbi::set_timer(deadline + TIMEBASE);
}
