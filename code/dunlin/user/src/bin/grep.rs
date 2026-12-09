//! grep: print the lines of standard input that contain a fixed
//! string. Exit code 0 if any line matched, 1 if none did.

#![no_std]
#![no_main]

use user::{Args, Lines, eprintln, write};

#[unsafe(no_mangle)]
fn main(args: Args) -> i32 {
    if args.len() != 2 {
        eprintln!("usage: grep TEXT");
        return 2;
    }
    let want = args.get(1).as_bytes();
    let mut input = Lines::new(0);
    let mut line = [0u8; 256];
    let mut found = false;
    while let Some(l) = input.next(&mut line) {
        if want.is_empty() || l.windows(want.len()).any(|w| w == want) {
            write(1, l);
            write(1, b"\n");
            found = true;
        }
    }
    if found { 0 } else { 1 }
}
