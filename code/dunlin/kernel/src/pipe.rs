//! A pipe: a small buffer in the kernel with two ends. Bytes written
//! to the write end come out of the read end, in order. A reader with
//! nothing to read sleeps until a writer writes; a writer with no room
//! sleeps until a reader reads. When the last write end is closed, a
//! reader that has emptied the buffer gets 0 bytes: the end of the
//! data.

use crate::lock::SpinLock;
use crate::{println, process, sched, trace, trap};
use alloc::{boxed::Box, vec, vec::Vec};
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// The buffer: one page, 4 KiB.
pub const SIZE: usize = 4096;

pub struct Pipe {
    pub id: usize, // a number for traces and the process list
    inner: SpinLock<Inner>,
}

struct Inner {
    ring: Box<[u8]>,      // SIZE bytes, on the heap
    start: usize,         // where the oldest byte is
    len: usize,           // how many bytes are waiting
    readers: usize,       // 1 while the read end is open, then 0
    writers: usize,       // the same for the write end
    sleepers: Vec<usize>, // tasks blocked on this pipe, either end
}

/// Why a write stopped.
pub struct NoReaders;

static NEXT_ID: AtomicUsize = AtomicUsize::new(1);

impl Pipe {
    /// A new pipe, with one read end and one write end open.
    pub fn new() -> Pipe {
        Pipe {
            id: NEXT_ID.fetch_add(1, Relaxed),
            inner: SpinLock::new(Inner {
                ring: vec![0; SIZE].into_boxed_slice(),
                start: 0,
                len: 0,
                readers: 1,
                writers: 1,
                sleepers: Vec::new(),
            }),
        }
    }

    /// Read up to `out.len()` bytes; sleep while the buffer is empty
    /// and a writer is left. 0 means the end: empty, and no writers.
    pub fn read(&self, out: &mut [u8]) -> usize {
        loop {
            // Look and sleep with interrupts off, as in chapter 5's
            // keyboard wait: a wake between the two would be lost.
            let were_on = trap::interrupts_off();
            let mut p = self.inner.lock();
            if p.len > 0 || p.writers == 0 {
                let n = p.take(out);
                let wake = core::mem::take(&mut p.sleepers);
                drop(p);
                wake_all(wake); // writers waiting for room
                trap::restore_interrupts(were_on);
                return n;
            }
            p.sleepers.push(sched::current());
            self.trace("read", "empty", p.len);
            drop(p);
            sched::block(); // until a write or a close wakes us
            trap::restore_interrupts(were_on);
        }
    }

    /// Write all of `data`, sleeping whenever the buffer is full.
    /// Err if no read end is open: nobody will ever read the bytes.
    pub fn write(&self, data: &[u8]) -> Result<usize, NoReaders> {
        let mut done = 0;
        while done < data.len() {
            let were_on = trap::interrupts_off();
            let mut p = self.inner.lock();
            if p.readers == 0 {
                drop(p);
                trap::restore_interrupts(were_on);
                return Err(NoReaders);
            }
            if p.len < SIZE {
                done += p.put(&data[done..]);
                let wake = core::mem::take(&mut p.sleepers);
                drop(p);
                wake_all(wake); // readers waiting for bytes
                trap::restore_interrupts(were_on);
                continue;
            }
            p.sleepers.push(sched::current());
            self.trace("write", "full", p.len);
            drop(p);
            sched::block(); // until a read or a close wakes us
            trap::restore_interrupts(were_on);
        }
        Ok(done)
    }

    /// The read end or the write end was closed: the last descriptor
    /// for it, in every process, is gone (fd.rs).
    pub fn close(&self, write_end: bool) {
        let wake = {
            let mut p = self.inner.lock_irq();
            if write_end {
                p.writers -= 1;
            } else {
                p.readers -= 1;
            }
            core::mem::take(&mut p.sleepers)
        };
        wake_all(wake); // a reader may now see the end, a writer an error
    }

    /// (bytes waiting, open read ends, open write ends)
    pub fn counts(&self) -> (usize, usize, usize) {
        let p = self.inner.lock_irq();
        (p.len, p.readers, p.writers)
    }

    fn trace(&self, what: &str, why: &str, len: usize) {
        if trace::on("pipe") {
            let pid = process::current().unwrap_or(0);
            println!(
                "[trace pipe] pipe {}: pid {pid} sleeps in {what}, buffer \
                 {why} ({len} bytes)",
                self.id
            );
        }
    }
}

impl Inner {
    /// Copy out as many waiting bytes as fit, oldest first. They may
    /// wrap around the end of the ring: then it is two copies.
    fn take(&mut self, out: &mut [u8]) -> usize {
        let n = out.len().min(self.len);
        let first = n.min(SIZE - self.start); // up to the ring's end
        out[..first].copy_from_slice(&self.ring[self.start..][..first]);
        out[first..n].copy_from_slice(&self.ring[..n - first]);
        self.start = (self.start + n) % SIZE;
        self.len -= n;
        n
    }

    /// Copy in as many bytes as there is room for, after the last.
    fn put(&mut self, data: &[u8]) -> usize {
        let n = data.len().min(SIZE - self.len);
        let end = (self.start + self.len) % SIZE;
        let first = n.min(SIZE - end);
        self.ring[end..][..first].copy_from_slice(&data[..first]);
        self.ring[..n - first].copy_from_slice(&data[first..n]);
        self.len += n;
        n
    }
}

fn wake_all(tasks: Vec<usize>) {
    for task in tasks {
        sched::wake(task);
    }
}
