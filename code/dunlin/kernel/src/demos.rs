//! Chapters 5, 6, 8 and 10's runs, one per cargo feature (see Cargo.toml).

use crate::frame::FRAME;
use crate::keyboard::{self, Key};
use crate::lock::{self, SpinLock};
use crate::sched::{self, set_preemption, spawn, wait, yield_now};
use crate::timer::{self, TIMEBASE, busy, now};
use crate::{finisher, net_card, println, programs, user, virtio};
use alloc::format;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

/// A `time` count as seconds, for printing: 10285080 -> "1.028 s".
fn secs(t: u64) -> (u64, u64) {
    (t / TIMEBASE, t % TIMEBASE / 10_000)
}

/// The long job: count the primes below `n` the slow way.
fn count_primes(n: u64) -> u64 {
    (2..n)
        .filter(|&k| (2..k).take_while(|d| d * d <= k).all(|d| k % d != 0))
        .count() as u64
}

const PRIMES_BELOW: u64 = 300_000;

/// Answer a key: say when it was typed and how long it waited.
fn answer(key: Key) {
    let t = now();
    let (s, ms) = secs(key.at);
    let c = if key.byte.is_ascii_graphic() {
        key.byte as char
    } else {
        ' '
    };
    println!(
        "key {:#04x} '{c}' typed at {s}.{ms:03} s, answered {} ms later",
        key.byte,
        (t - key.at) / 10_000
    );
}

/// The wall: one thing at a time. A key typed during the long job
/// waits until the job is over.
pub fn one_thing() {
    println!("main: counting primes below {PRIMES_BELOW}, then keys");
    let n = count_primes(PRIMES_BELOW);
    let (s, ms) = secs(now());
    println!("main: {n} primes, done at {s}.{ms:03} s");
    while let Some(key) = keyboard::take() {
        answer(key);
    }
}

/// The same two jobs as two tasks; the timer takes turns between them.
pub fn primes_and_keys() {
    set_preemption(true);
    let job = spawn("primes", || {
        let n = count_primes(PRIMES_BELOW);
        let (s, ms) = secs(now());
        println!("primes: {n} primes, done at {s}.{ms:03} s");
    });
    spawn("keys", || {
        loop {
            answer(keyboard::wait()); // sleeps until a key arrives
        }
    });
    wait(&[job]);
    sched::report();
}

/// Step 1: two tasks, one CPU, taking turns by hand.
pub fn ab() {
    let a = spawn("A", || letters("A"));
    let b = spawn("B", || letters("B"));
    wait(&[a, b]);
}

fn letters(name: &str) {
    for i in 1..=3 {
        println!("{name} {i}");
        yield_now();
    }
}

/// A task that never yields, with and without preemption.
pub fn hog(preempt: bool) {
    set_preemption(preempt);
    println!("main: preemption {}", if preempt { "on" } else { "off" });
    let a = spawn("A", || polite("A"));
    let b = spawn("B", || polite("B"));
    spawn("hog", || {
        println!("hog: working, never yielding");
        loop {
            busy(1000);
        }
    });
    wait(&[a, b]);
    println!("main: A and B are done; the hog is still running");
}

fn polite(name: &str) {
    for i in 1..=3 {
        println!("{name} {i}");
        busy(20); // 20 ms of work
        yield_now();
    }
}

/// Three tasks that never yield, for two seconds: who got how much?
pub fn fairness() {
    set_preemption(true);
    let end = now() + 2 * TIMEBASE;
    END.store(end, Relaxed);
    let spin = || {
        while now() < END.load(Relaxed) {
            core::hint::spin_loop();
        }
    };
    let ids = [spawn("A", spin), spawn("B", spin), spawn("C", spin)];
    wait(&ids);
    println!("fairness: {} ticks", timer::ticks());
    sched::report();
}

static END: AtomicU64 = AtomicU64::new(0);
static STOP: AtomicBool = AtomicBool::new(false);

/// What a switch costs: yields with nobody else ready (no switch),
/// then yields between main and one other task (two switches each).
pub fn switch_cost() {
    let n = 100_000;
    let t0 = now();
    for _ in 0..n {
        yield_now();
    }
    let t1 = now();
    let pong = spawn("pong", || {
        while !STOP.load(Relaxed) {
            yield_now();
        }
    });
    yield_now(); // let pong start
    let t2 = now();
    for _ in 0..n {
        yield_now();
    }
    let t3 = now();
    STOP.store(true, Relaxed);
    wait(&[pong]);
    println!(
        "switch cost: {n} yields, nobody else ready: {} counts",
        t1 - t0
    );
    println!(
        "switch cost: {n} yields to pong and back: {} counts",
        t3 - t2
    );
}

/// A counter two tasks add to, with no lock. (SAFETY, below: none.
/// Two tasks use it at once; that is the bug this run shows.)
struct Racy(UnsafeCell<u64>);
// SAFETY: not sound, on purpose: see above.
unsafe impl Sync for Racy {}
static COUNTER: Racy = Racy(UnsafeCell::new(0));
static LOCKED: SpinLock<u64> = SpinLock::new(0);
const ADDS: u64 = 1_000_000;

/// Load, add 1, store: three steps a tick can come between.
fn add_racy() {
    let c = COUNTER.0.get();
    for _ in 0..ADDS {
        // SAFETY: none (see Racy). volatile: do every load and store.
        unsafe { c.write_volatile(c.read_volatile() + 1) };
    }
}

fn add_locked() {
    for _ in 0..ADDS {
        *LOCKED.lock() += 1;
    }
}

pub fn race() {
    set_preemption(true);
    let ids = [spawn("add1", add_racy), spawn("add2", add_racy)];
    wait(&ids);
    // SAFETY: both tasks are done; only main reads it now.
    let got = unsafe { COUNTER.0.get().read_volatile() };
    println!(
        "race: no lock: {} adds, counter = {got}, lost {}",
        2 * ADDS,
        2 * ADDS - got
    );
    let ids = [spawn("add3", add_locked), spawn("add4", add_locked)];
    wait(&ids);
    let got = *LOCKED.lock();
    println!(
        "race: spin lock: {} adds, counter = {got}, lost {}",
        2 * ADDS,
        2 * ADDS - got
    );
    println!("race: a task found the lock taken {} times", lock::waits());
}

static X: SpinLock<()> = SpinLock::new(());
static Y: SpinLock<()> = SpinLock::new(());

/// Two tasks, two locks. `left` takes X then Y. `right` takes Y then
/// X, or, with the lock-order feature, X then Y like `left`.
pub fn deadlock() {
    set_preemption(true);
    let ids = [spawn("left", left), spawn("right", right)];
    wait(&ids);
    println!("main: left and right are done");
}

fn left() {
    let _x = X.lock();
    println!("left: has X, wants Y");
    busy(50);
    let _y = Y.lock();
    println!("left: has X and Y");
}

fn right() {
    if cfg!(feature = "lock-order") {
        println!("right: wants X");
        let _x = X.lock();
        busy(50);
        let _y = Y.lock();
        println!("right: has X and Y");
    } else {
        let _y = Y.lock();
        println!("right: has Y, wants X");
        busy(50);
        let _x = X.lock();
        println!("right: has Y and X");
    }
}

// Chapter 6's runs.

/// The wall: a kernel task with a wild store takes everyone down.
pub fn kernel_bug() {
    let a = spawn("A", || polite("A"));
    let b = spawn("B", || polite("B"));
    spawn("wild", || {
        println!("wild: a store to the kernel's code at 0x80200000");
        // SAFETY: none, on purpose: the bug this run shows.
        unsafe { (0x8020_0000 as *mut u64).write_volatile(0) };
    });
    wait(&[a, b]);
    println!("main: A and B are done");
}

/// The other wall: a kernel task turns interrupts off and loops.
pub fn irq_off() {
    set_preemption(true);
    let a = spawn("A", || polite("A"));
    let b = spawn("B", || polite("B"));
    spawn("frozen", || {
        println!("frozen: interrupts off, then a loop");
        crate::trap::interrupts_off();
        loop {
            core::hint::spin_loop();
        }
    });
    wait(&[a, b]);
    println!("main: A and B are done");
}

/// Two copies of one user program, taking turns by sched_yield.
pub fn hello_user() {
    let ids = [
        user::spawn("hello", programs::hello),
        user::spawn("hello", programs::hello),
    ];
    for id in ids {
        user::show(id);
    }
    wait(&ids);
    println!("main: both programs are done");
}

/// Three programs that break the rules, and one that does not.
pub fn protect() {
    set_preemption(true);
    let wild = user::spawn("wild", programs::wild);
    let csr = user::spawn("csr", programs::csr);
    user::spawn("spin", programs::spin);
    let steady = user::spawn("steady", programs::steady);
    wait(&[wild, csr, steady]);
    println!("main: steady is done; spin is still looping");
    sched::report();
}

/// A program that hands the kernel bad pointers.
pub fn bad_pointer() {
    let id = user::spawn("badptr", programs::badptr);
    wait(&[id]);
}

/// A million getpid calls from U-mode, against chapter 3's ebreaks.
pub fn syscall_cost() {
    let t0 = now();
    let id = user::spawn("bench", programs::bench);
    wait(&[id]);
    let t1 = now();
    println!(
        "syscall cost: {} getpid calls from U-mode took {} time counts",
        programs::BENCH_CALLS,
        t1 - t0
    );
    crate::trap::measure(1_000_000);
}

/// Chapter 8: sector 0 as the Mac wrote it, then sector 1: what an
/// earlier boot left there, and a new line written over it.
pub fn disk_demo() {
    let mut sector = [0u8; virtio::SECTOR];
    virtio::read(0, &mut sector).expect("read sector 0");
    println!("disk: sector 0: {}", Text(&sector));
    virtio::read(1, &mut sector).expect("read sector 1");
    println!("disk: sector 1: {}", Text(&sector));
    // "dunlin was here: boot N": N one more than what we found.
    let prefix = b"dunlin was here: boot ";
    let boot = match sector.strip_prefix(&prefix[..]) {
        Some(rest) => rest
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .fold(0, |n, &c| n * 10 + (c - b'0') as u32),
        None => 0,
    } + 1;
    let line = format!("dunlin was here: boot {boot}");
    sector.fill(0);
    sector[..line.len()].copy_from_slice(line.as_bytes());
    virtio::write(1, &sector).expect("write sector 1");
    let mut back = [0u8; virtio::SECTOR];
    virtio::read(1, &mut back).expect("read sector 1 again");
    println!("disk: wrote sector 1, read it back: {}", Text(&back));
    finisher::exit(if back == sector { 0 } else { 1 })
}

/// The printable start of a sector, and how many 0 bytes follow it.
struct Text<'a>(&'a [u8]);

impl core::fmt::Display for Text<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        let len = self.0.iter().position(|&c| c == 0).unwrap_or(self.0.len());
        let zeros = self.0[len..].iter().filter(|&&c| c == 0).count();
        write!(f, "\"")?;
        for &c in &self.0[..len] {
            if c.is_ascii_graphic() || c == b' ' {
                write!(f, "{}", c as char)?;
            } else {
                write!(f, "\\x{c:02x}")?;
            }
        }
        write!(f, "\", then {zeros} zero bytes")
    }
}

/// Chapter 8: how fast the disk is, as QEMU emulates it. Read the
/// first 8 MiB one sector per request, then 8 sectors (4 KiB) per
/// request; then write 1 MiB, 4 KiB per request, at the end of the
/// disk. Times in `time` counts (10 per microsecond).
pub fn disk_cost() {
    let mut buf = [0u8; FRAME];
    let total: u64 = 8 << 20;
    let disk = virtio::sectors() * virtio::SECTOR as u64;
    assert!(
        disk >= 2 * total,
        "disk-cost wants a disk of 16 MiB or more"
    );
    for per in [1u64, 8] {
        let len = (per as usize) * virtio::SECTOR;
        let n = total / len as u64;
        let t0 = timer::now();
        for i in 0..n {
            virtio::read(i * per, &mut buf[..len]).expect("read");
        }
        report("read", n, len, timer::now() - t0);
    }
    let n = (1 << 20) / FRAME as u64;
    let start = virtio::sectors() - n * 8;
    let t0 = timer::now();
    for i in 0..n {
        virtio::write(start + i * 8, &buf).expect("write");
    }
    report("write", n, FRAME, timer::now() - t0);
    finisher::exit(0)
}

fn report(what: &str, n: u64, len: usize, counts: u64) {
    let bytes = n * len as u64;
    // MB/s = bytes / (counts / 10^7) / 10^6, in tenths.
    let tenths = bytes * 100 / counts;
    println!(
        "disk cost: {what} {n} x {len} bytes in {counts} time counts: \
         {}.{} MB/s, {} counts per request",
        tenths / 10,
        tenths % 10,
        counts / n
    );
}

/// Chapter 10, before any TCP/IP: one frame made by hand. An ARP
/// request (RFC 826) asks everyone on the wire "who has 10.0.2.2?
/// tell 10.0.2.15"; QEMU's router answers with its MAC address.
pub fn frame_demo() {
    let mac = net_card::mac();
    let mut frame = [0u8; 42];
    // The Ethernet header: to everyone, from us, type 0x0806 (ARP).
    frame[0..6].fill(0xff);
    frame[6..12].copy_from_slice(&mac);
    frame[12..14].copy_from_slice(&[0x08, 0x06]);
    // ARP: Ethernet (1) and IPv4 (0x0800), 6- and 4-byte addresses,
    // operation 1 (a request), our two addresses, then the asked one.
    frame[14..22].copy_from_slice(&[0, 1, 0x08, 0x00, 6, 4, 0, 1]);
    frame[22..28].copy_from_slice(&mac);
    frame[28..32].copy_from_slice(&[10, 0, 2, 15]);
    frame[38..42].copy_from_slice(&[10, 0, 2, 2]); // whose MAC?
    println!("net: sending {} bytes:", frame.len());
    hex(&frame);
    assert!(net_card::send(&frame), "no free transmit buffer");
    let mut buf = [0u8; net_card::MAX_FRAME];
    let deadline = now() + TIMEBASE; // one second
    let len = loop {
        if let Some(len) = net_card::receive(&mut buf) {
            break len;
        }
        if now() > deadline {
            println!("net: no answer in one second");
            finisher::exit(1);
        }
        // SAFETY: wfi only pauses until an interrupt (the card's).
        unsafe { core::arch::asm!("wfi") };
    };
    println!(
        "net: received {len} bytes after {} interrupt(s) from the card:",
        net_card::rx_interrupts()
    );
    hex(&buf[..len]);
    let reply = &buf[..len];
    if len >= 42 && reply[12..14] == [0x08, 0x06] && reply[21] == 2 {
        let who = &reply[28..32];
        let at: [u8; 6] = reply[22..28].try_into().unwrap();
        println!(
            "net: ARP reply: {}.{}.{}.{} is at {}",
            who[0],
            who[1],
            who[2],
            who[3],
            net_card::Mac(at)
        );
    }
    finisher::exit(0)
}

/// Bytes in hexadecimal, 16 to a line, with the offset in front.
fn hex(bytes: &[u8]) {
    for (row, line) in bytes.chunks(16).enumerate() {
        let mut s = alloc::string::String::new();
        for b in line {
            s.push_str(&format!(" {b:02x}"));
        }
        println!("  {:04x}:{s}", row * 16);
    }
}
