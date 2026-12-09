//! dunlin's self-tests: with `--features selftest` they run at boot,
//! reported in one fixed line, then QEMU exits with the result.

use crate::uart::{LSR_THR_EMPTY, UART0, Uart};
use crate::{finisher, print, println, timer, trap};
use core::fmt::{self, Write};

const TESTS: &[(&str, fn())] = &[
    ("format_hex", format_hex),
    ("format_padding", format_padding),
    ("full_buffer_is_an_error", full_buffer_is_an_error),
    ("uart_is_ready", uart_is_ready),
    ("finisher_codes", finisher_codes),
    ("breakpoint_trap_returns", breakpoint_trap_returns),
    ("time_counts_up", time_counts_up),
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
