//! The console as a file: what descriptors 0, 1 and 2 usually stand
//! for. Writing prints. Reading gives one line at a time, edited
//! first: the kernel shows each key as it is typed (echo), Backspace
//! takes the last one back, and Enter hands the line to the reader.
//! Ctrl-D on an empty line is the end of the input.

use crate::lock::SpinLock;
use crate::{keyboard, print};
use alloc::{collections::VecDeque, vec::Vec};

const BACKSPACE: u8 = 0x7f; // what a terminal sends for the key
const CTRL_H: u8 = 0x08; // what some terminals send instead
const CTRL_D: u8 = 0x04;
const LINE_MAX: usize = 128;

/// Bytes of a finished line that a reader has not taken yet.
static READY: SpinLock<VecDeque<u8>> = SpinLock::new(VecDeque::new());

/// Read up to `max` bytes. If a finished line is waiting, from it;
/// otherwise edit a new line first. An empty answer: the end (Ctrl-D).
pub fn read(max: usize) -> Vec<u8> {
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
    loop {
        match keyboard::wait().byte {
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
