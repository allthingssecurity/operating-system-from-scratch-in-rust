//! The network card: QEMU's virtio-net device, in a virtio slot like
//! the disk. It has two virtqueues: queue 0 receives (the device fills
//! buffers we posted in advance), queue 1 transmits (the device reads
//! frames we post). Each buffer starts with a 12-byte header the card
//! and the driver use to talk about the frame; ours is all zeros.
//! Spec: virtio 1.x, 5.1 (network device), 2.7 (split virtqueues).

use crate::frame::{self, FRAME};
use crate::lock::SpinLock;
use crate::virtio::{self, AVAIL, DEVICE_WRITES, Desc, QUEUE, USED};
use crate::{net, println};
use core::sync::atomic::{AtomicU64, Ordering, fence};

/// Device id 1: a network card (spec 5.1.1).
const NET_DEVICE: u32 = 1;
/// Feature bit 5, VIRTIO_NET_F_MAC: the card's address is in its
/// config space (spec 5.1.3).
const MAC_FEATURE: u64 = 1 << 5;
/// struct virtio_net_hdr with VERSION_1: 12 bytes (spec 5.1.6).
const HEADER: usize = 12;
/// The longest Ethernet frame without its checksum: 14 + 1500 bytes.
pub const MAX_FRAME: usize = 1514;
/// Queue numbers (spec 5.1.2).
const RX: u32 = 0;
const TX: u32 = 1;
/// The available ring's flag "no interrupt when you use these"
/// (spec 2.7.7): we do not need to hear about finished sends.
const NO_INTERRUPT: u16 = 1;

struct Card {
    base: usize,
    irq: usize,
    mac: [u8; 6],
    rx: Queue,
    tx: Queue,
    tx_free: u8, // bit i: transmit buffer i is ours again
}

/// One virtqueue in its frame, a buffer (a frame) per descriptor, and
/// how far we have got in each ring.
struct Queue {
    ring: usize,
    bufs: [usize; QUEUE],
    avail: u16, // entries we have put in the available ring
    used: u16,  // entries of the used ring we have taken
}

static CARD: SpinLock<Option<Card>> = SpinLock::new(None);
static RX_INTERRUPTS: AtomicU64 = AtomicU64::new(0);

impl Queue {
    fn new(base: usize, index: u32) -> Queue {
        let (ring, _max) = virtio::add_queue(base, index);
        let mut bufs = [0; QUEUE];
        for b in &mut bufs {
            *b = frame::alloc().expect("no frame for a network buffer");
        }
        Queue {
            ring,
            bufs,
            avail: 0,
            used: 0,
        }
    }

    /// Descriptor `i`: `len` bytes of buffer `i`.
    fn describe(&self, i: usize, len: usize, flags: u16) {
        let desc = Desc {
            addr: self.bufs[i] as u64,
            len: len as u32,
            flags,
            next: 0,
        };
        // SAFETY: descriptor i of QUEUE, in our ring's frame.
        unsafe { (self.ring as *mut Desc).add(i).write_volatile(desc) };
    }

    /// Offer descriptor `i` to the device (the available ring).
    fn post(&mut self, i: usize) {
        let ring16 = (self.ring + AVAIL) as *mut u16;
        // SAFETY: flags, idx, then ring[QUEUE]: all in our frame.
        unsafe {
            ring16
                .add(2 + self.avail as usize % QUEUE)
                .write_volatile(i as u16);
            fence(Ordering::SeqCst); // the entry before the index
            self.avail = self.avail.wrapping_add(1);
            ring16.add(1).write_volatile(self.avail);
            fence(Ordering::SeqCst); // the index before the notify
        }
    }

    /// The next entry the device has finished: (descriptor, length).
    fn take(&mut self) -> Option<(usize, usize)> {
        if virtio::used_index(self.ring) == self.used {
            return None;
        }
        let at = self.ring + USED + 4 + 8 * (self.used as usize % QUEUE);
        // SAFETY: used ring entry {u32 id, u32 len}, in our frame.
        let (id, len) = unsafe {
            let e = at as *const u32;
            (e.read_volatile(), e.add(1).read_volatile())
        };
        self.used = self.used.wrapping_add(1);
        Some((id as usize, len as usize))
    }
}

/// Find the card, agree on features, read its MAC address, set up both
/// queues and post every receive buffer. Returns its interrupt source.
pub fn init() -> Option<usize> {
    let (base, irq) = virtio::scan(NET_DEVICE, false)?;
    let accepted = virtio::start(base, virtio::VERSION_1 | MAC_FEATURE);
    let mut mac = [0u8; 6];
    for (i, byte) in mac.iter_mut().enumerate() {
        let at = base + virtio::CONFIG + i;
        // SAFETY: config space byte i: the MAC (spec 5.1.4).
        *byte = unsafe { (at as *const u8).read_volatile() };
    }
    let mut rx = Queue::new(base, RX);
    let tx = Queue::new(base, TX);
    // Receive: every buffer goes to the device now, so a frame that
    // arrives has somewhere to go before we ask for it.
    for i in 0..QUEUE {
        rx.describe(i, FRAME, DEVICE_WRITES);
        rx.post(i);
    }
    // SAFETY: the transmit ring's flags, in our frame.
    unsafe { ((tx.ring + AVAIL) as *mut u16).write_volatile(NO_INTERRUPT) };
    virtio::ready(base);
    virtio::w32(base + virtio::QUEUE_NOTIFY, RX); // buffers are waiting
    println!(
        "net: virtio-net at {base:#x}, irq {irq}, features {accepted:#x}, \
         MAC {}",
        Mac(mac)
    );
    println!(
        "net: {QUEUE} receive buffers posted, {QUEUE} transmit buffers free"
    );
    *CARD.lock_irq() = Some(Card {
        base,
        irq,
        mac,
        rx,
        tx,
        tx_free: 0xff,
    });
    Some(irq)
}

pub fn irq() -> usize {
    CARD.lock_irq().as_ref().map_or(0, |c| c.irq)
}

pub fn mac() -> [u8; 6] {
    CARD.lock_irq().as_ref().map_or([0; 6], |c| c.mac)
}

pub fn rx_interrupts() -> u64 {
    RX_INTERRUPTS.load(Ordering::Relaxed)
}

/// Take the next frame the card received, copy it into `out`, and give
/// the buffer back to the device. Returns the frame's length.
pub fn receive(out: &mut [u8; MAX_FRAME]) -> Option<usize> {
    let mut guard = CARD.lock_irq();
    let c = guard.as_mut()?;
    let (i, len) = c.rx.take()?;
    let n = len.saturating_sub(HEADER).min(MAX_FRAME);
    // SAFETY: the device wrote `len` bytes into buffer i (a frame of
    // ours) and is done with it until we post it again.
    unsafe {
        let from = (c.rx.bufs[i] + HEADER) as *const u8;
        core::ptr::copy_nonoverlapping(from, out.as_mut_ptr(), n);
    }
    c.rx.post(i); // the buffer is the device's again
    virtio::w32(c.base + virtio::QUEUE_NOTIFY, RX);
    Some(n)
}

/// Is a transmit buffer free?
pub fn can_send() -> bool {
    let mut guard = CARD.lock_irq();
    guard.as_mut().is_some_and(|c| {
        reclaim(c);
        c.tx_free != 0
    })
}

/// Take back the transmit buffers the device has finished with.
fn reclaim(c: &mut Card) {
    while let Some((i, _)) = c.tx.take() {
        c.tx_free |= 1 << i;
    }
}

/// Send one frame: a zero header, then the frame, in a free buffer.
/// False if every buffer is still on its way out.
pub fn send(frame: &[u8]) -> bool {
    let mut guard = CARD.lock_irq();
    let Some(c) = guard.as_mut() else {
        return false;
    };
    reclaim(c);
    if c.tx_free == 0 || frame.len() > MAX_FRAME {
        return false;
    }
    let i = c.tx_free.trailing_zeros() as usize;
    c.tx_free &= !(1 << i);
    // SAFETY: buffer i is ours (its bit was set): a frame, big enough.
    unsafe {
        let buf = c.tx.bufs[i] as *mut u8;
        core::ptr::write_bytes(buf, 0, HEADER); // flags 0, GSO_NONE
        let to = buf.add(HEADER);
        core::ptr::copy_nonoverlapping(frame.as_ptr(), to, frame.len());
    }
    c.tx.describe(i, HEADER + frame.len(), 0); // the device reads it
    c.tx.post(i);
    virtio::w32(c.base + virtio::QUEUE_NOTIFY, TX);
    true
}

/// The card interrupted: a frame arrived. Say we saw it, then let the
/// network stack (net.rs) take what came in.
pub fn on_interrupt() {
    {
        let guard = CARD.lock_irq();
        let Some(c) = guard.as_ref() else { return };
        let why = virtio::r32(c.base + virtio::INTERRUPT_STATUS);
        virtio::w32(c.base + virtio::INTERRUPT_ACK, why);
    }
    RX_INTERRUPTS.fetch_add(1, Ordering::Relaxed);
    net::poll();
}

/// A MAC address, printed the usual way: 52:54:00:12:34:56.
pub struct Mac(pub [u8; 6]);

impl core::fmt::Display for Mac {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        let m = self.0;
        write!(
            f,
            "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
            m[0], m[1], m[2], m[3], m[4], m[5]
        )
    }
}
