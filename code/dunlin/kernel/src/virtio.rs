//! The disk: QEMU's virtio block device, found in one of the `virt`
//! machine's eight virtio slots. The kernel and the device share three
//! tables in RAM (a virtqueue): the kernel writes a request into the
//! descriptors and puts its number in the available ring; the device
//! does the work, puts the number in the used ring and interrupts us.
//! Register offsets and bits: the virtio 1.x specification, 4.2.2
//! (MMIO), 2.7 (split virtqueues) and 5.2.6 (block requests).
//! Chapter 10: the start-up steps and the queue layout are shared with
//! the network card (net_card.rs), so they are `pub` here.

use crate::frame::{self, FRAME};
use crate::lock::SpinLock;
use crate::{println, sched, trap};
use core::sync::atomic::{Ordering, fence};

/// QEMU hw/riscv/virt.c (v10.1.3): eight slots of 0x1000 bytes from
/// 0x1000_1000, interrupt sources 1 to 8.
pub const FIRST_SLOT: usize = 0x1000_1000;
pub const SLOTS: usize = 8;

// The MMIO registers, as offsets from a slot's address (spec 4.2.2).
const MAGIC_VALUE: usize = 0x000; // "virt", 0x7472_6976
const VERSION: usize = 0x004; // 2 for a virtio 1.x device
const DEVICE_ID: usize = 0x008; // 0 empty, 1 a network card, 2 a disk
const DEVICE_FEATURES: usize = 0x010;
const DEVICE_FEATURES_SEL: usize = 0x014;
const DRIVER_FEATURES: usize = 0x020;
const DRIVER_FEATURES_SEL: usize = 0x024;
const QUEUE_SEL: usize = 0x030;
const QUEUE_SIZE_MAX: usize = 0x034;
const QUEUE_SIZE: usize = 0x038;
const QUEUE_READY: usize = 0x044;
pub const QUEUE_NOTIFY: usize = 0x050;
pub const INTERRUPT_STATUS: usize = 0x060;
pub const INTERRUPT_ACK: usize = 0x064;
const STATUS: usize = 0x070;
const QUEUE_DESC: usize = 0x080; // low 32 bits; high at +4
const QUEUE_DRIVER: usize = 0x090; // the available ring
const QUEUE_DEVICE: usize = 0x0a0; // the used ring
pub const CONFIG: usize = 0x100; // the device's own settings

const MAGIC: u32 = 0x7472_6976;
const BLOCK_DEVICE: u32 = 2;

// Device status bits (spec 2.1), set one by one as we go.
const ACKNOWLEDGE: u32 = 1; // we saw the device
const DRIVER: u32 = 2; // we know how to drive it
const DRIVER_OK: u32 = 4; // ready: requests may come
const FEATURES_OK: u32 = 8; // we agree on the features

/// Feature bit 32, VIRTIO_F_VERSION_1: "I am a 1.x driver". The only
/// one the disk accepts.
pub const VERSION_1: u64 = 1 << 32;

/// Entries in our queue: one request takes three, so 8 is plenty.
pub const QUEUE: usize = 8;

// Where the three tables sit in their frame (spec 2.7: 16-byte
// descriptors aligned to 16, the available ring to 2, used to 4).
pub const AVAIL: usize = 16 * QUEUE; // 128
pub const USED: usize = 256;

// Descriptor flags (spec 2.7.5).
const NEXT: u16 = 1; // the request goes on in descriptor `next`
pub const DEVICE_WRITES: u16 = 2; // the device writes here (we read)

// Request types and the status the device writes (spec 5.2.6).
const READ: u32 = 0; // VIRTIO_BLK_T_IN
const WRITE: u32 = 1; // VIRTIO_BLK_T_OUT
const OK: u8 = 0;

pub const SECTOR: usize = 512;

/// One descriptor: "`len` bytes at physical address `addr`".
#[repr(C)]
pub struct Desc {
    pub addr: u64,
    pub len: u32,
    pub flags: u16,
    pub next: u16,
}

struct Disk {
    base: usize,     // its slot
    irq: usize,      // its PLIC source
    sectors: u64,    // its size
    ring: usize,     // the frame with the three tables
    header: usize,   // a frame: the request header, and the status
    data: usize,     // a frame: the bytes read or to write
    next_avail: u16, // our next available ring index
    waiter: usize,   // the task waiting for the answer
    busy: bool,      // a request is out (one at a time)
}

/// The interrupt handler takes this lock too: take it with lock_irq.
static DISK: SpinLock<Option<Disk>> = SpinLock::new(None);

pub fn r32(addr: usize) -> u32 {
    // SAFETY: a device register in a virtio slot, which memory.rs maps.
    unsafe { (addr as *const u32).read_volatile() }
}

pub fn w32(addr: usize, value: u32) {
    // SAFETY: as in r32.
    unsafe { (addr as *mut u32).write_volatile(value) }
}

/// Write a 64-bit address into a Low/High register pair.
fn w64(addr: usize, value: usize) {
    w32(addr, value as u32);
    w32(addr + 4, (value >> 32) as u32);
}

/// Look at all eight slots and set up the first disk found. Returns
/// its interrupt source, for the PLIC.
pub fn init() -> Option<usize> {
    let (base, irq) = scan(BLOCK_DEVICE, true)?;
    setup(base, irq);
    Some(irq)
}

/// Look at all eight slots (saying what is in each if `show`) and
/// return the slot and interrupt source of the first 1.x device with
/// this id.
pub fn scan(want: u32, show: bool) -> Option<(usize, usize)> {
    let mut empty = 0;
    let mut found = None;
    for slot in 0..SLOTS {
        let base = FIRST_SLOT + slot * 0x1000;
        let (magic, version) = (r32(base + MAGIC_VALUE), r32(base + VERSION));
        let id = r32(base + DEVICE_ID);
        if magic != MAGIC || id == 0 {
            empty += 1;
            continue;
        }
        if show {
            println!(
                "virtio: {base:#x}: magic {magic:#x}, version {version}, \
             device id {id}, irq {}",
                slot + 1
            );
        }
        if id == want && found.is_none() {
            if version != 2 {
                println!(
                    "virtio: a legacy device; start QEMU with \
                     -global virtio-mmio.force-legacy=false"
                );
                continue;
            }
            found = Some((base, slot + 1));
        }
    }
    if show {
        println!("virtio: {empty} of {SLOTS} slots empty");
    }
    found
}

/// The disk's start-up: spec 3.1.1's steps (start), queue 0, ready.
fn setup(base: usize, irq: usize) {
    start(base, VERSION_1);
    let (ring, max) = add_queue(base, 0);
    ready(base);
    let sectors =
        r32(base + CONFIG) as u64 | (r32(base + CONFIG + 4) as u64) << 32;
    println!(
        "virtio: queue 0: {QUEUE} entries (the device allows {max}), at \
         {ring:#x}; the disk has {sectors} sectors ({} KiB)",
        sectors / 2
    );
    *DISK.lock_irq() = Some(Disk {
        base,
        irq,
        sectors,
        ring,
        header: frame::alloc().expect("no frame for a request"),
        data: frame::alloc().expect("no frame for a request"),
        next_avail: 0,
        waiter: 0,
        busy: false,
    });
}

/// The first steps of spec 3.1.1: reset, say hello, agree on features
/// (the ones in `wanted` that the device offers). Returns those.
pub fn start(base: usize, wanted: u64) -> u64 {
    let status = |s| w32(base + STATUS, s);
    status(0); // reset
    status(ACKNOWLEDGE);
    status(ACKNOWLEDGE | DRIVER);
    // Features: 64 bits, read 32 at a time.
    let mut offered = 0u64;
    for half in 0..2 {
        w32(base + DEVICE_FEATURES_SEL, half);
        offered |= (r32(base + DEVICE_FEATURES) as u64) << (32 * half);
    }
    let accepted = offered & wanted;
    for half in 0..2 {
        w32(base + DRIVER_FEATURES_SEL, half);
        w32(base + DRIVER_FEATURES, (accepted >> (32 * half)) as u32);
    }
    println!(
        "virtio: features: the device offers {offered:#x}, we accept \
         {accepted:#x}"
    );
    status(ACKNOWLEDGE | DRIVER | FEATURES_OK);
    assert!(
        r32(base + STATUS) & FEATURES_OK != 0,
        "virtio: the device refused our features"
    );
    accepted
}

/// Hand the device queue number `index`: a frame with its three
/// tables. Returns the frame and the most entries the device allows.
pub fn add_queue(base: usize, index: u32) -> (usize, usize) {
    w32(base + QUEUE_SEL, index);
    let max = r32(base + QUEUE_SIZE_MAX) as usize;
    assert!(max >= QUEUE, "virtio: queue {index} is too small");
    w32(base + QUEUE_SIZE, QUEUE as u32);
    // RAM is mapped at its own address, so a frame's address is also
    // the physical address the device needs.
    let ring = frame::alloc().expect("no frame for the virtqueue");
    w64(base + QUEUE_DESC, ring);
    w64(base + QUEUE_DRIVER, ring + AVAIL);
    w64(base + QUEUE_DEVICE, ring + USED);
    w32(base + QUEUE_READY, 1);
    (ring, max)
}

/// The last step: the driver is ready, requests may come.
pub fn ready(base: usize) {
    let all = ACKNOWLEDGE | DRIVER | FEATURES_OK | DRIVER_OK;
    w32(base + STATUS, all);
}

/// The disk's size, in sectors.
pub fn sectors() -> u64 {
    DISK.lock_irq().as_ref().map_or(0, |d| d.sectors)
}

pub fn irq() -> usize {
    DISK.lock_irq().as_ref().map_or(0, |d| d.irq)
}

#[derive(Debug)]
pub enum Error {
    NoDisk,
    OutOfRange, // past the end of the disk
    Refused,    // the device's status byte was not OK
}

/// What a request does with the caller's bytes.
enum Buf<'a> {
    Into(&'a mut [u8]), // a read: the device's bytes go here
    From(&'a [u8]),     // a write: these bytes go to the disk
}

/// Read sectors from `sector` on into `buf` (1 to 8 sectors' worth).
pub fn read(sector: u64, buf: &mut [u8]) -> Result<(), Error> {
    request(sector, Buf::Into(buf))
}

/// Write `buf` (1 to 8 sectors' worth) to the disk from `sector` on.
pub fn write(sector: u64, buf: &[u8]) -> Result<(), Error> {
    request(sector, Buf::From(buf))
}

/// One request, start to end: fill in the three descriptors, offer the
/// request in the available ring, tell the device, and sleep until it
/// shows up in the used ring.
fn request(sector: u64, mut buf: Buf) -> Result<(), Error> {
    let (kind, len) = match &buf {
        Buf::Into(b) => (READ, b.len()),
        Buf::From(b) => (WRITE, b.len()),
    };
    assert!(len.is_multiple_of(SECTOR) && len > 0 && len <= FRAME);
    let count = (len / SECTOR) as u64;
    let were_on = trap::interrupts_off();
    let (ring, header, data) = {
        let mut guard = DISK.lock();
        let Some(d) = guard.as_mut() else {
            trap::restore_interrupts(were_on);
            return Err(Error::NoDisk);
        };
        if sector + count > d.sectors {
            trap::restore_interrupts(were_on);
            return Err(Error::OutOfRange);
        }
        assert!(!d.busy, "virtio: two requests at once");
        d.busy = true;
        d.waiter = sched::current();
        (d.ring, d.header, d.data)
    };
    // SAFETY (this block): `ring`, `header` and `data` are our frames,
    // and the device touches them only after the notify below.
    unsafe {
        // The header: type, a reserved word, the sector (spec 5.2.6).
        let h = header as *mut u32;
        h.write_volatile(kind);
        h.add(1).write_volatile(0);
        (header as *mut u64).add(1).write_volatile(sector);
        let status = (header + 16) as *mut u8;
        status.write_volatile(0xff); // the device will overwrite it
        if let Buf::From(b) = &buf {
            core::ptr::copy_nonoverlapping(b.as_ptr(), data as *mut u8, len);
        }
        let data_flags = if kind == READ { DEVICE_WRITES } else { 0 };
        let desc = ring as *mut Desc;
        desc.write_volatile(Desc {
            addr: header as u64,
            len: 16,
            flags: NEXT,
            next: 1,
        });
        desc.add(1).write_volatile(Desc {
            addr: data as u64,
            len: len as u32,
            flags: data_flags | NEXT,
            next: 2,
        });
        desc.add(2).write_volatile(Desc {
            addr: status as u64,
            len: 1,
            flags: DEVICE_WRITES,
            next: 0,
        });
    }
    let (base, avail) = {
        let mut guard = DISK.lock();
        let d = guard.as_mut().unwrap();
        let avail = d.next_avail;
        d.next_avail = avail.wrapping_add(1);
        (d.base, avail)
    };
    // SAFETY: the available ring is in our frame: flags (2 bytes), idx
    // (2 bytes), then ring[QUEUE] of descriptor numbers.
    unsafe {
        let ring16 = (ring + AVAIL) as *mut u16;
        ring16.add(2 + avail as usize % QUEUE).write_volatile(0); // head
        fence(Ordering::SeqCst); // the entry before the index
        ring16.add(1).write_volatile(avail.wrapping_add(1));
        fence(Ordering::SeqCst); // the index before the notify
    }
    w32(base + QUEUE_NOTIFY, 0); // queue 0 has news
    // Sleep until the device has used our request. Interrupts are off
    // from the check to the sleep, so the wake cannot come in between.
    while used_index(ring) == avail {
        if sched::current() == 0 {
            // main has nobody to hand the CPU to: it waits in wfi.
            trap::enable_interrupts();
            // SAFETY: wfi only pauses until an interrupt.
            unsafe { core::arch::asm!("wfi") };
            trap::interrupts_off();
        } else {
            sched::block();
        }
    }
    DISK.lock().as_mut().unwrap().busy = false;
    // SAFETY: the device is done with both frames (it said so).
    let status = unsafe { ((header + 16) as *const u8).read_volatile() };
    if let (Buf::Into(b), OK) = (&mut buf, status) {
        // SAFETY: as above; `data` holds `len` bytes from the device.
        unsafe {
            core::ptr::copy_nonoverlapping(
                data as *const u8,
                b.as_mut_ptr(),
                len,
            )
        };
    }
    trap::restore_interrupts(were_on);
    if status == OK {
        Ok(())
    } else {
        Err(Error::Refused)
    }
}

/// The used ring's index: how many requests the device has finished.
pub fn used_index(ring: usize) -> u16 {
    fence(Ordering::SeqCst);
    // SAFETY: the used ring's idx, at byte 2 of the used ring.
    unsafe { ((ring + USED + 2) as *const u16).read_volatile() }
}

/// The disk interrupted: say we saw it, and wake whoever waits.
pub fn on_interrupt() {
    let guard = DISK.lock_irq();
    let Some(d) = guard.as_ref() else { return };
    let why = r32(d.base + INTERRUPT_STATUS);
    w32(d.base + INTERRUPT_ACK, why);
    let (waiter, busy) = (d.waiter, d.busy);
    drop(guard);
    if busy {
        sched::wake(waiter);
    }
}
