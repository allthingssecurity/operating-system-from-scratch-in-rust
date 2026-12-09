//! A spin lock: a flag that lets one task at a time at the data behind
//! it. Taking it is one atomic swap; a task that finds the flag already
//! set tries again, in a loop, until the holder clears it.

use crate::{sched, trap};
use alloc::collections::VecDeque;
use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

pub struct SpinLock<T> {
    locked: AtomicU32, // 0 free, 1 taken
    value: UnsafeCell<T>,
}

// SAFETY: the flag lets only one holder at a time reach `value`.
unsafe impl<T: Send> Sync for SpinLock<T> {}

/// How many times a task found a lock taken and had to spin.
static WAITS: AtomicU64 = AtomicU64::new(0);

pub fn waits() -> u64 {
    WAITS.load(Ordering::Relaxed)
}

impl<T> SpinLock<T> {
    pub const fn new(value: T) -> Self {
        SpinLock {
            locked: AtomicU32::new(0),
            value: UnsafeCell::new(value),
        }
    }

    /// Take the lock, spinning while another task holds it.
    pub fn lock(&self) -> Guard<'_, T> {
        // swap is one amoswap.w.aq: write 1, get the old value back,
        // with nothing able to come between the read and the write.
        if self.locked.swap(1, Ordering::Acquire) == 1 {
            WAITS.fetch_add(1, Ordering::Relaxed);
            while self.locked.swap(1, Ordering::Acquire) == 1 {
                core::hint::spin_loop();
            }
        }
        Guard {
            lock: self,
            irq: None,
        }
    }

    /// Take the lock with interrupts off: for data that a trap handler
    /// takes too. The guard turns them back on (if they were on).
    pub fn lock_irq(&self) -> Guard<'_, T> {
        let were_on = trap::interrupts_off();
        let mut guard = self.lock();
        guard.irq = Some(were_on);
        guard
    }
}

/// The right to use the value; dropping it frees the lock.
pub struct Guard<'a, T> {
    lock: &'a SpinLock<T>,
    irq: Option<bool>, // Some(were interrupts on?) for lock_irq
}

impl<T> Deref for Guard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: we hold the lock, so nobody else uses the value.
        unsafe { &*self.lock.value.get() }
    }
}

impl<T> DerefMut for Guard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: as in deref.
        unsafe { &mut *self.lock.value.get() }
    }
}

impl<T> Drop for Guard<'_, T> {
    fn drop(&mut self) {
        // Release: a fence, then a plain store of 0, so our writes to
        // the value are done before the flag says "free".
        self.lock.locked.store(0, Ordering::Release);
        if let Some(were_on) = self.irq {
            trap::restore_interrupts(were_on);
        }
    }
}

/// Chapter 8: a lock whose waiters sleep instead of spinning, for
/// work that itself sleeps (a disk request takes many ticks). A
/// waiter leaves the run queue and the holder wakes it on release.
pub struct SleepLock {
    state: SpinLock<(bool, VecDeque<usize>)>, // held? who waits
}

impl SleepLock {
    pub const fn new() -> Self {
        SleepLock {
            state: SpinLock::new((false, VecDeque::new())),
        }
    }

    pub fn acquire(&self) {
        loop {
            // Look and sleep with interrupts off, as keyboard::wait does.
            let were_on = trap::interrupts_off();
            let mut s = self.state.lock();
            if !s.0 {
                s.0 = true;
                drop(s);
                trap::restore_interrupts(were_on);
                return;
            }
            s.1.push_back(sched::current());
            drop(s);
            sched::block();
            trap::restore_interrupts(were_on);
        }
    }

    pub fn release(&self) {
        let mut s = self.state.lock_irq();
        s.0 = false;
        if let Some(next) = s.1.pop_front() {
            sched::wake(next);
        }
    }
}
