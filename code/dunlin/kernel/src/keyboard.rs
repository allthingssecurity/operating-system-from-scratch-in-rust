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

/// Keys not yet taken: a ring of RING. The handler takes this lock
/// too, so tasks take it with interrupts off.
struct Keys {
    ring: [Key; RING],
    first: usize,
    len: usize,
}

/// Chapter 9: 256, not 16, so a whole command line typed or pasted
/// at once fits while the shell is busy.
const RING: usize = 256;

static KEYS: SpinLock<Keys> = SpinLock::new(Keys {
    ring: [Key { byte: 0, at: 0 }; RING],
    first: 0,
    len: 0,
});

/// Chapter 9: Ctrl-P prints the process list, whoever is reading.
const CTRL_P: u8 = 0x10;

/// The task blocked in `wait`, or NOBODY.
static WAITER: AtomicUsize = AtomicUsize::new(NOBODY);
const NOBODY: usize = usize::MAX;

/// The UART interrupted: queue every byte it holds, wake the waiter.
pub fn on_interrupt() {
    let mut uart = Uart::new(UART0);
    while let Some(byte) = uart.get() {
        if byte == CTRL_P {
            crate::process::list(); // chapter 9: who is doing what
            continue;
        }
        let mut keys = KEYS.lock_irq();
        if keys.len < RING {
            let at = (keys.first + keys.len) % RING;
            keys.ring[at] = Key {
                byte,
                at: timer::now(),
            };
            keys.len += 1;
        } // a key past RING before anyone looks is dropped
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
    keys.first = (keys.first + 1) % RING;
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

/// Chapter 11: is a key waiting (for ppoll)?
pub fn waiting() -> bool {
    KEYS.lock_irq().len > 0
}

/// Chapter 11: sleep until a key is waiting, and leave it there.
pub fn wait_ready() {
    loop {
        let were_on = trap::interrupts_off();
        if waiting() {
            trap::restore_interrupts(were_on);
            return;
        }
        WAITER.store(sched::current(), Relaxed);
        sched::block();
        trap::restore_interrupts(were_on);
    }
}
