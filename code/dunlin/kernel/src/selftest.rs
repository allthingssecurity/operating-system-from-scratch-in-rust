//! dunlin's self-tests: with `--features selftest` they run at boot,
//! reported in one fixed line, then QEMU exits with the result.

use crate::fd::File;
use crate::frame::{self, FRAME};
use crate::lock::{SleepLock, SpinLock};
use crate::paging::{self, R, U, W, X};
use crate::pipe::{self, Pipe};
use crate::uart::{LSR_THR_EMPTY, UART0, Uart};
use crate::{
    exec, finisher, heap, print, println, sched, space, timer, trap, user,
    virtio,
};
use alloc::{boxed::Box, format, sync::Arc, vec, vec::Vec};
use core::fmt::{self, Write};
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

const TESTS: &[(&str, fn())] = &[
    ("format_hex", format_hex),
    ("format_padding", format_padding),
    ("full_buffer_is_an_error", full_buffer_is_an_error),
    ("uart_is_ready", uart_is_ready),
    ("finisher_codes", finisher_codes),
    ("breakpoint_trap_returns", breakpoint_trap_returns),
    ("time_counts_up", time_counts_up),
    (
        "frames_are_distinct_aligned_zeroed",
        frames_are_distinct_aligned_zeroed,
    ),
    ("freed_frame_comes_back", freed_frame_comes_back),
    ("code_is_read_and_run_only", code_is_read_and_run_only),
    ("address_zero_is_not_mapped", address_zero_is_not_mapped),
    ("box_and_vec", box_and_vec),
    ("freed_block_is_reused", freed_block_is_reused),
    ("string_format", string_format),
    ("heap_grows_by_frames", heap_grows_by_frames),
    ("yield_runs_another_task", yield_runs_another_task),
    ("tasks_take_turns_in_order", tasks_take_turns_in_order),
    ("spin_lock_guards_its_value", spin_lock_guards_its_value),
    ("interrupts_off_and_back", interrupts_off_and_back),
    ("kernel_pages_have_no_u_bit", kernel_pages_have_no_u_bit),
    ("user_table_shares_the_kernel", user_table_shares_the_kernel),
    ("bad_pointers_are_refused", bad_pointers_are_refused),
    ("loader_maps_each_segment", loader_maps_each_segment),
    ("loader_refuses_a_bad_file", loader_refuses_a_bad_file),
    ("argv_is_on_the_new_stack", argv_is_on_the_new_stack),
    ("virtio_slots_are_mapped", virtio_slots_are_mapped),
    ("sleep_lock_sleeps_and_wakes", sleep_lock_sleeps_and_wakes),
    ("pipe_keeps_bytes_in_order", pipe_keeps_bytes_in_order),
    ("pipe_wraps_around_its_ring", pipe_wraps_around_its_ring),
    (
        "pipe_without_writers_is_at_end",
        pipe_without_writers_is_at_end,
    ),
    ("pipe_without_readers_refuses", pipe_without_readers_refuses),
    // Chapter 10.
    ("checksum_of_a_known_packet", checksum_of_a_known_packet),
    (
        "mac_address_prints_with_colons",
        mac_address_prints_with_colons,
    ),
    // Chapter 11.
    ("paths_are_made_absolute", paths_are_made_absolute),
    ("auxv_follows_the_environment", auxv_follows_the_environment),
];

/// Run every test. A failing test panics, and the panic handler ends
/// QEMU with exit code 1; reaching the last line means all passed.
pub fn run() -> ! {
    for (name, test) in TESTS {
        print!("test {name} ... ");
        test();
        println!("ok");
    }
    println!("selftest: {} passed, 0 failed", TESTS.len());
    finisher::exit(0)
}

/// A second `fmt::Write`: formatted text into a fixed array, so a test
/// can compare what `write!` produced.
struct Buf<const N: usize> {
    bytes: [u8; N],
    len: usize,
}

impl<const N: usize> Buf<N> {
    fn new() -> Self {
        Buf {
            bytes: [0; N],
            len: 0,
        }
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap()
    }
}

impl<const N: usize> Write for Buf<N> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let end = self.len + s.len();
        if end > N {
            return Err(fmt::Error);
        }
        self.bytes[self.len..end].copy_from_slice(s.as_bytes());
        self.len = end;
        Ok(())
    }
}

fn format_hex() {
    let mut buf = Buf::<32>::new();
    write!(buf, "{:#x}", 0x8020_0000usize).unwrap();
    assert_eq!(buf.as_str(), "0x80200000");
}

fn format_padding() {
    let mut buf = Buf::<32>::new();
    write!(buf, "[{:>4}|{:<3}|{:02}]", 42, 7, 5).unwrap();
    assert_eq!(buf.as_str(), "[  42|7  |05]");
}

fn full_buffer_is_an_error() {
    let mut buf = Buf::<4>::new();
    assert!(write!(buf, "hello").is_err());
}

fn uart_is_ready() {
    let lsr = Uart::new(UART0).line_status();
    assert!(lsr & LSR_THR_EMPTY != 0, "lsr = {lsr:#04x}");
}

fn finisher_codes() {
    assert_eq!(finisher::encode(0), 0x5555);
    assert_eq!(finisher::encode(1), 0x0001_3333);
}

fn breakpoint_trap_returns() {
    let before = trap::breakpoints();
    // SAFETY: ebreak traps to trap_handler, which steps over it.
    unsafe { core::arch::asm!("ebreak") };
    assert_eq!(trap::breakpoints(), before + 1);
}

fn time_counts_up() {
    let t0 = timer::now();
    let t1 = timer::now();
    assert!(t0 > 0 && t1 >= t0, "t0 = {t0}, t1 = {t1}");
}

fn frames_are_distinct_aligned_zeroed() {
    let free = frame::free_count();
    let a = frame::alloc().unwrap();
    let b = frame::alloc().unwrap();
    assert!(a != b && a.is_multiple_of(FRAME) && b.is_multiple_of(FRAME));
    assert_eq!(frame::free_count(), free - 2);
    // SAFETY: `a` is a frame we own, mapped at its own address.
    let bytes = unsafe { core::slice::from_raw_parts(a as *const u8, FRAME) };
    assert!(bytes.iter().all(|&byte| byte == 0));
    frame::free(b);
    frame::free(a);
    assert_eq!(frame::free_count(), free);
}

fn freed_frame_comes_back() {
    let a = frame::alloc().unwrap();
    frame::free(a);
    assert_eq!(frame::alloc(), Some(a)); // the free list's head
    frame::free(a);
}

fn code_is_read_and_run_only() {
    let code = code_is_read_and_run_only as *const () as usize;
    let pte = paging::walk(paging::root(), code, false).unwrap();
    assert_eq!(pte & (R | W | X), R | X);
}

fn address_zero_is_not_mapped() {
    assert_eq!(paging::walk(paging::root(), 0, false), None);
}

fn box_and_vec() {
    let b = Box::new(42u64);
    assert_eq!(*b, 42);
    let v: Vec<usize> = (1..=1000).collect();
    assert_eq!(v.iter().sum::<usize>(), 500_500);
    assert!(v.as_ptr() as usize >= heap::HEAP_START);
}

fn freed_block_is_reused() {
    let first = Box::new(1u64);
    let at = &*first as *const u64;
    drop(first);
    let second = Box::new(2u64);
    assert_eq!(&*second as *const u64, at);
}

fn string_format() {
    let s = format!("{} KiB in a {}", 4, "frame");
    assert_eq!(s, "4 KiB in a frame");
}

fn heap_grows_by_frames() {
    let (mapped, free) = (heap::mapped(), frame::free_count());
    let big: Vec<u8> = Vec::with_capacity(64 * 1024);
    assert!(heap::mapped() >= mapped + 64 * 1024);
    assert!(frame::free_count() <= free - 16);
    drop(big); // back on the 64 KiB free list, still mapped
}

static RAN: AtomicU64 = AtomicU64::new(0);

fn yield_runs_another_task() {
    let id = sched::spawn("t", || RAN.store(1, Relaxed));
    sched::wait(&[id]); // main yields until t is done
    assert_eq!(RAN.load(Relaxed), 1);
}

/// Three tasks each append their digit twice, yielding in between:
/// round robin gives 1 2 3 1 2 3.
fn tasks_take_turns_in_order() {
    RAN.store(0, Relaxed);
    let ids = [
        sched::spawn("t1", || step(1)),
        sched::spawn("t2", || step(2)),
        sched::spawn("t3", || step(3)),
    ];
    sched::wait(&ids);
    assert_eq!(RAN.load(Relaxed), 123_123);
}

fn step(digit: u64) {
    for _ in 0..2 {
        RAN.store(RAN.load(Relaxed) * 10 + digit, Relaxed);
        sched::yield_now();
    }
}

fn spin_lock_guards_its_value() {
    let lock = SpinLock::new(1u64);
    *lock.lock() += 1;
    let guard = lock.lock();
    assert_eq!(*guard, 2);
}

fn interrupts_off_and_back() {
    let were_on = trap::interrupts_off();
    assert!(were_on, "interrupts are on in the self-tests");
    assert!(!trap::interrupts_off());
    trap::restore_interrupts(were_on);
    assert!(trap::interrupts_off());
    trap::restore_interrupts(true);
}

fn kernel_pages_have_no_u_bit() {
    for va in [0x8020_0000, UART0, heap::HEAP_START] {
        let pte = paging::walk(paging::root(), va, false).unwrap();
        assert_eq!(pte & U, 0, "{va:#x} is open to U-mode");
    }
}

fn user_table_shares_the_kernel() {
    let root = user::new_table();
    // The kernel's code translates the same way in both tables.
    let code = user_table_shares_the_kernel as *const () as usize;
    assert_eq!(
        paging::walk(root, code, false),
        paging::walk(paging::root(), code, false)
    );
    assert_eq!(paging::walk(root, user::CODE, false), None);
    frame::free(root);
}

fn bad_pointers_are_refused() {
    let ignore = |_: &[u8]| {};
    // main's page table is the kernel's: no page in it has U = 1.
    assert!(user::read(0x8020_0000, 16, ignore).is_err());
    assert!(user::read(0, 1, ignore).is_err());
    assert!(user::read(usize::MAX - 8, 16, ignore).is_err()); // wraps
}

/// Chapter 8: exec reads programs from the disk, which the self-tests
/// do not need; the loader's tests use two programs built in.
fn program(name: &str) -> (&'static str, &'static [u8]) {
    macro_rules! bytes {
        ($name:literal) => {
            include_bytes!(concat!(env!("USER_PROGRAMS"), "/", $name))
        };
    }
    match name {
        "init" => ("init", bytes!("init")),
        _ => ("args", bytes!("args")),
    }
}

fn loader_maps_each_segment() {
    let free = frame::free_count();
    let (name, bytes) = program("init");
    let loaded = exec::load(name, bytes, &[], &[]).unwrap();
    let flags =
        |va| paging::walk(loaded.root, va, false).unwrap() & (R | W | X | U);
    assert_eq!(loaded.entry, 0x4000_0000);
    assert_eq!(flags(0x4000_0000), R | X | U); // code
    assert_eq!(flags(exec::STACK_TOP - 1), R | W | U); // stack
    space::free(loaded.root);
    assert_eq!(frame::free_count(), free); // every frame came back
}

fn loader_refuses_a_bad_file() {
    let (_, bytes) = program("init");
    let mut bad = Vec::from(bytes);
    bad[0x12] = 62; // machine 62: x86-64
    let free = frame::free_count(); // (after the Vec: the heap grows)
    assert!(exec::load("bad", &bad, &[], &[]).is_err());
    assert!(exec::load("cut", &bytes[..100], &[], &[]).is_err());
    assert_eq!(frame::free_count(), free);
}

fn argv_is_on_the_new_stack() {
    let (name, bytes) = program("args");
    let args = [Vec::from(b"args"), Vec::from(b"hi")];
    let loaded = exec::load(name, bytes, &args, &[]).unwrap();
    let word = |va| space::read_word(loaded.root, va).unwrap();
    assert_eq!(loaded.sp % 16, 0);
    assert_eq!(word(loaded.sp), 2); // argc
    let hi = space::read_str(loaded.root, word(loaded.sp + 16), 8);
    assert_eq!(hi.unwrap(), b"hi"); // argv[1]
    assert_eq!(word(loaded.sp + 24), 0); // the end of argv
    space::free(loaded.root);
}

fn virtio_slots_are_mapped() {
    for slot in 0..virtio::SLOTS {
        let va = virtio::FIRST_SLOT + slot * FRAME;
        let pte = paging::walk(paging::root(), va, false).unwrap();
        assert_eq!(paging::pte_address(pte), va); // at its own address
        assert_eq!(pte & (R | W | X | U), R | W); // the kernel's only
    }
}

static SLEEPY: SleepLock = SleepLock::new();

/// t1 takes the lock and yields while holding it; t2 finds it taken
/// and sleeps; t1 lets go, which wakes t2. Order: 1, 2 waits, 1 done,
/// 2 in.
fn sleep_lock_sleeps_and_wakes() {
    RAN.store(0, Relaxed);
    let t1 = sched::spawn("t1", || {
        SLEEPY.acquire();
        RAN.store(1, Relaxed);
        sched::yield_now(); // t2 runs and must sleep
        sched::yield_now();
        RAN.store(RAN.load(Relaxed) * 10 + 3, Relaxed);
        SLEEPY.release();
    });
    let t2 = sched::spawn("t2", || {
        RAN.store(RAN.load(Relaxed) * 10 + 2, Relaxed);
        SLEEPY.acquire(); // asleep until t1 releases
        RAN.store(RAN.load(Relaxed) * 10 + 4, Relaxed);
        SLEEPY.release();
    });
    sched::wait(&[t1, t2]);
    assert_eq!(RAN.load(Relaxed), 1234);
}

// Chapter 9: pipes, used from the kernel (no process needed).

fn pipe_keeps_bytes_in_order() {
    let p = Pipe::new();
    assert!(p.write(b"hello, ").is_ok() && p.write(b"pipe").is_ok());
    assert_eq!(p.counts(), (11, 1, 1)); // 11 bytes waiting, both ends
    let mut out = [0u8; 16];
    assert_eq!(p.read(&mut out), 11);
    assert_eq!(&out[..11], b"hello, pipe");
}

fn pipe_wraps_around_its_ring() {
    let p = Pipe::new();
    let a: Vec<u8> = (0..3000u32).map(|i| i as u8).collect();
    let mut out = vec![0u8; 3000];
    for _ in 0..3 {
        // The second and third rounds cross the end of the 4 KiB ring.
        assert_eq!(p.write(&a).ok(), Some(3000));
        assert_eq!(p.read(&mut out), 3000);
        assert!(out == a);
    }
    assert_eq!(pipe::SIZE, 4096);
}

fn pipe_without_writers_is_at_end() {
    let p = Arc::new(Pipe::new());
    let (r, w) = (File::PipeRead(p.clone()), File::PipeWrite(p.clone()));
    assert!(p.write(b"last").is_ok());
    drop(w); // the only write end: closed
    let mut out = [0u8; 8];
    assert_eq!(p.read(&mut out), 4); // what was written still comes
    assert_eq!(p.read(&mut out), 0); // then the end, without sleeping
    drop(r);
    assert_eq!(p.counts(), (0, 0, 0));
}

fn pipe_without_readers_refuses() {
    let p = Arc::new(Pipe::new());
    let w = File::PipeWrite(p.clone());
    drop(File::PipeRead(p.clone())); // nobody will ever read
    assert!(p.write(b"lost").is_err());
    drop(w);
}

/// RFC 1071's own example: the words 0x0001 0xf203 0xf4f5 0xf6f7 sum
/// to 0xddf2 (with the carry folded in), so the checksum is 0x220d.
fn checksum_of_a_known_packet() {
    let bytes = [0x00, 0x01, 0xf2, 0x03, 0xf4, 0xf5, 0xf6, 0xf7];
    assert_eq!(crate::net::checksum(&bytes), 0x220d);
    // A packet with its checksum in place sums to 0 (checks as 0).
    let mut echo = [8, 0, 0, 0, 0xd0, 0xd0, 0, 1, b'h', b'i'];
    let sum = crate::net::checksum(&echo);
    echo[2..4].copy_from_slice(&sum.to_be_bytes());
    assert_eq!(crate::net::checksum(&echo), 0);
}

fn mac_address_prints_with_colons() {
    let mac = crate::net_card::Mac([0x52, 0x54, 0, 0x12, 0x34, 0x56]);
    assert_eq!(format!("{mac}"), "52:54:00:12:34:56");
}

fn paths_are_made_absolute() {
    use crate::process::normalize;
    assert_eq!(normalize(b"/etc", b"motd"), b"/etc/motd");
    assert_eq!(normalize(b"/etc", b"../bin/./ls"), b"/bin/ls");
    assert_eq!(normalize(b"/", b"/usr//bin/"), b"/usr/bin");
    assert_eq!(normalize(b"/", b".."), b"/");
}

/// The Linux stack: argc, argv and 0, envp and 0, then (key, value)
/// pairs: here AT_PHENT is 56 and AT_PAGESZ 4096, and the last pair
/// is (AT_NULL, 0).
fn auxv_follows_the_environment() {
    let (name, bytes) = program("args");
    let args = [Vec::from(b"args")];
    let env = [Vec::from(b"PATH=/usr/bin")];
    let loaded = exec::load(name, bytes, &args, &env).unwrap();
    let word = |i: usize| space::read_word(loaded.root, loaded.sp + 8 * i);
    let word = |i| word(i).unwrap();
    assert_eq!((word(0), word(2)), (1, 0)); // argc; the end of argv
    let path = space::read_str(loaded.root, word(3), 32).unwrap();
    assert_eq!(path, b"PATH=/usr/bin");
    assert_eq!(word(4), 0); // the end of envp
    let mut pairs = Vec::new();
    for i in (5..).step_by(2) {
        pairs.push((word(i), word(i + 1)));
        if word(i) == 0 {
            break;
        }
    }
    assert!(pairs.contains(&(4, 56)) && pairs.contains(&(6, 4096)));
    assert_eq!(pairs.last(), Some(&(0, 0)));
    space::free(loaded.root);
}
