//! Keys typed in the terminal arrive at the UART. Its interrupt puts
//! each one in a small queue and wakes the task waiting for a key.

use crate::lock::SpinLock;
use crate::uart::{UART0, Uart};
use crate::{sched, timer, trap};
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// A key and the `time` it arrived at.
#[derive(Clone, Copy)]
pub struct Key {
    pub byte: u8,
    pub at: u64,
}

/// Keys not yet taken: a ring of 16. The handler takes this lock too,
/// so tasks take it with interrupts off.
struct Keys {
    ring: [Key; 16],
    first: usize,
    len: usize,
}

static KEYS: SpinLock<Keys> = SpinLock::new(Keys {
    ring: [Key { byte: 0, at: 0 }; 16],
    first: 0,
    len: 0,
});

/// The task blocked in `wait`, or NOBODY.
static WAITER: AtomicUsize = AtomicUsize::new(NOBODY);
const NOBODY: usize = usize::MAX;

/// The UART interrupted: queue every byte it holds, wake the waiter.
pub fn on_interrupt() {
    let mut uart = Uart::new(UART0);
    while let Some(byte) = uart.get() {
        let mut keys = KEYS.lock_irq();
        if keys.len < 16 {
            let at = (keys.first + keys.len) % 16;
            keys.ring[at] = Key {
                byte,
                at: timer::now(),
            };
            keys.len += 1;
        } // a 17th key before anyone looks is dropped
    }
    let waiter = WAITER.swap(NOBODY, Relaxed);
    if waiter != NOBODY {
        sched::wake(waiter);
    }
}

/// Take a key if one is waiting.
pub fn take() -> Option<Key> {
    let mut keys = KEYS.lock_irq();
    if keys.len == 0 {
        return None;
    }
    let key = keys.ring[keys.first];
    keys.first = (keys.first + 1) % 16;
    keys.len -= 1;
    Some(key)
}

/// Sleep until a key arrives, and take it.
pub fn wait() -> Key {
    loop {
        // Check and sleep with interrupts off: a key that arrived
        // between the check and the sleep would wake nobody.
        let were_on = trap::interrupts_off();
        if let Some(key) = take() {
            trap::restore_interrupts(were_on);
            return key;
        }
        WAITER.store(sched::current(), Relaxed);
        sched::block();
        trap::restore_interrupts(were_on);
    }
}
