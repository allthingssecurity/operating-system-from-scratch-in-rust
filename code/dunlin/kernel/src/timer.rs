//! The timer: the `time` CSR counts up 10 million times a second, and
//! the firmware interrupts us when it passes a deadline we choose.
//! Chapter 5: a tick every 10 ms, and each tick may end a task's turn.

use crate::{csr, net, sbi, sched};
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// `time` counts per second on QEMU's `virt` machine: the device tree's
/// `timebase-frequency` (10 MHz, so one count is 100 ns).
pub const TIMEBASE: u64 = 10_000_000;

/// The time slice: one tick every 10 ms, 100 a second.
pub const SLICE: u64 = TIMEBASE / 100;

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

/// Ask for the first tick, one slice from now.
pub fn start() {
    let first = now() + SLICE;
    DEADLINE.store(first, Relaxed);
    sbi::set_timer(first);
    csr::set!("sie", STIE); // SAFETY: timer traps reach trap_handler
}

/// Called by the trap handler on each timer interrupt.
pub fn on_tick() {
    TICKS.store(TICKS.load(Relaxed) + 1, Relaxed);
    // Ask for the next tick first: the scheduler may switch to another
    // task, and we come back here only when this one runs again.
    let next = DEADLINE.load(Relaxed) + SLICE;
    DEADLINE.store(next, Relaxed);
    sbi::set_timer(next);
    net::poll(); // chapter 10: TCP's clocks run on the tick too
    sched::on_tick();
}

/// Run in a loop (no yield) until `time` passes `ms` milliseconds
/// from now: work that keeps the CPU busy.
pub fn busy(ms: u64) {
    let end = now() + ms * (TIMEBASE / 1000);
    while now() < end {
        core::hint::spin_loop();
    }
}
