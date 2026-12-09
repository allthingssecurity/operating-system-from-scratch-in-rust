//! producer N: write N MiB to standard output, 4 KiB at a time.

#![no_std]
#![no_main]

use user::{Args, eprintln, write};

#[unsafe(no_mangle)]
fn main(args: Args) -> i32 {
    let mib: usize = match args.len() {
        2 => args.get(1).parse().unwrap_or(1),
        _ => 1,
    };
    let chunk = [b'x'; 4096];
    for _ in 0..mib * 256 {
        let n = write(1, &chunk);
        if n != chunk.len() as isize {
            eprintln!("producer: write returned {n}");
            return 1;
        }
    }
    0
}
