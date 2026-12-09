//! The console as a file: what descriptors 0, 1 and 2 usually stand
//! for. Writing prints. Reading gives one line at a time, edited
//! first: the kernel shows each key as it is typed (echo), Backspace
//! takes the last one back, and Enter hands the line to the reader.
//! Ctrl-D on an empty line is the end of the input.

use crate::lock::SpinLock;
use crate::{keyboard, print};
use alloc::{collections::VecDeque, vec::Vec};
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

const BACKSPACE: u8 = 0x7f; // what a terminal sends for the key
const CTRL_H: u8 = 0x08; // what some terminals send instead
const CTRL_D: u8 = 0x04;
const LINE_MAX: usize = 128;
const ESC: u8 = 0x1b;

/// Where the line editor is in an escape sequence (chapter 11).
#[derive(Clone, Copy, PartialEq)]
enum Escape {
    No,
    Esc,
    Csi,
    Done,
}

/// Bytes of a finished line that a reader has not taken yet.
static READY: SpinLock<VecDeque<u8>> = SpinLock::new(VecDeque::new());

/// Read up to `max` bytes. If a finished line is waiting, from it;
/// otherwise edit a new line first. An empty answer: the end (Ctrl-D).
pub fn read(max: usize) -> Vec<u8> {
    if RAW.load(Relaxed) {
        return read_raw(max); // chapter 11: a program edits for itself
    }
    if READY.lock_irq().is_empty() {
        let line = edit_line();
        READY.lock_irq().extend(line);
    }
    let mut ready = READY.lock_irq();
    let n = max.min(ready.len());
    ready.drain(..n).collect()
}

/// Collect keys until Enter, showing each one: the line editor.
fn edit_line() -> Vec<u8> {
    let mut line = Vec::new();
    let mut escape = Escape::No;
    loop {
        let byte = keyboard::wait().byte;
        // Chapter 11: a sequence that starts with ESC (an arrow key,
        // or a terminal's answer to busybox's "where is the cursor?",
        // ESC [ 6 n) is dropped whole, so none of it lands in the line.
        escape = match (escape, byte) {
            (Escape::No, ESC) => Escape::Esc,
            (Escape::Esc, b'[') => Escape::Csi,
            (Escape::Csi, b'0'..=b'?') => Escape::Csi, // digits and ;
            (Escape::No, _) => Escape::No,
            _ => Escape::Done, // the sequence's last byte
        };
        if escape != Escape::No {
            if escape == Escape::Done {
                escape = Escape::No;
            }
            continue;
        }
        match byte {
            b'\r' | b'\n' => {
                print::bytes(b"\n"); // the terminal sends \r for Enter
                line.push(b'\n');
                return line;
            }
            BACKSPACE | CTRL_H => {
                if line.pop().is_some() {
                    // Back one place, a space over the old key, back
                    // again: the key disappears from the screen.
                    print::bytes(b"\x08 \x08");
                }
            }
            // On an empty line, the end; otherwise, the line so far.
            CTRL_D => return line,
            key @ b' '..=b'~' if line.len() < LINE_MAX => {
                print::bytes(&[key]); // echo
                line.push(key);
            }
            _ => {} // other control keys, or a line that is full
        }
    }
}

// Chapter 11: the console as a Linux terminal. A program reads and
// changes its settings with ioctl (TCGETS, TCSETS): Linux's `struct
// termios` for riscv64 (include/uapi/asm-generic/termbits.h), 36 bytes:
// four 32-bit flag words (input, output, control, local), a line
// discipline byte and 19 control characters.
pub const TERMIOS_SIZE: usize = 36;
const ICRNL: u32 = 0o400; // input: Enter's \r arrives as \n
const OPOST: u32 = 0o1; // output: processed (\n goes out as \r\n)
const ONLCR: u32 = 0o4;
const CS8: u32 = 0o60; // control: 8-bit bytes, receiver on, 38400 baud
const CREAD: u32 = 0o200;
const B38400: u32 = 0o17;
pub const ICANON: u32 = 0o2; // local: lines, edited (our line editor)
pub const ECHO: u32 = 0o10; // local: show each key as it is typed
const ISIG: u32 = 0o1;
const ECHOE: u32 = 0o20;
const VERASE: usize = 2; // the control characters we name: Backspace,
const VEOF: usize = 4; // Ctrl-D, and the two raw-mode counts
const VMIN: usize = 6;

/// The settings now: line editing and echo on, as at boot.
static TERMIOS: SpinLock<[u8; TERMIOS_SIZE]> = SpinLock::new([0; TERMIOS_SIZE]);
static RAW: AtomicBool = AtomicBool::new(false);
static NO_ECHO: AtomicBool = AtomicBool::new(false);
static NO_CRNL: AtomicBool = AtomicBool::new(false);

fn flags_at(t: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(t[4 * i..4 * i + 4].try_into().unwrap())
}

/// TCGETS: the settings, as Linux lays them out.
pub fn termios() -> [u8; TERMIOS_SIZE] {
    let mut t = TERMIOS.lock_irq();
    if flags_at(&*t, 2) == 0 {
        // First use: what the console does from boot on.
        let words = [ICRNL, OPOST | ONLCR, B38400 | CS8 | CREAD, 0];
        let local = ICANON | ECHO | ISIG | ECHOE;
        for (i, w) in words.iter().enumerate() {
            let w = if i == 3 { local } else { *w };
            t[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
        }
        t[17 + VERASE] = BACKSPACE;
        t[17 + VEOF] = CTRL_D;
        t[17 + VMIN] = 1;
    }
    *t
}

/// TCSETS: a program switches line editing (ICANON), echo (ECHO) or
/// the \r-to-\n change (ICRNL) off or on. The rest is kept but means
/// nothing to dunlin.
pub fn set_termios(new: &[u8; TERMIOS_SIZE]) {
    termios(); // the defaults, if this is the first use
    *TERMIOS.lock_irq() = *new;
    let local = flags_at(new, 3);
    RAW.store(local & ICANON == 0, Relaxed);
    NO_ECHO.store(local & ECHO == 0, Relaxed);
    NO_CRNL.store(flags_at(new, 0) & ICRNL == 0, Relaxed);
}

/// Read in raw mode: whatever keys are there (at least one, waiting
/// for it), each byte as it came, shown only if ECHO is on.
fn read_raw(max: usize) -> Vec<u8> {
    let mut out: Vec<u8> = READY.lock_irq().drain(..).collect();
    if out.is_empty() {
        out.push(keyboard::wait().byte);
    }
    while out.len() < max {
        match keyboard::take() {
            Some(key) => out.push(key.byte),
            None => break,
        }
    }
    if !NO_CRNL.load(Relaxed) {
        for b in out.iter_mut().filter(|b| **b == b'\r') {
            *b = b'\n';
        }
    }
    if !NO_ECHO.load(Relaxed) {
        print::bytes(&out);
    }
    out
}

/// For ppoll: is there something to read right now?
pub fn has_input() -> bool {
    !READY.lock_irq().is_empty() || keyboard::waiting()
}
