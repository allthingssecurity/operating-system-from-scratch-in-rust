//! echo: write the arguments, with spaces between, then a newline.

#![no_std]
#![no_main]

use user::{Args, write};

#[unsafe(no_mangle)]
fn main(args: Args) -> i32 {
    let mut line = [0u8; 256];
    let mut len = 0;
    for i in 1..args.len() {
        let word = args.get(i).as_bytes();
        let sep: &[u8] = if i > 1 { b" " } else { b"" };
        for &b in sep.iter().chain(word) {
            if len < line.len() - 1 {
                line[len] = b;
                len += 1;
            }
        }
    }
    line[len] = b'\n';
    // One write for the whole line, to whatever descriptor 1 is.
    if write(1, &line[..=len]) < 0 { 1 } else { 0 }
}
