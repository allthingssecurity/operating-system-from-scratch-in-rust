//! consumer: read standard input to its end; print how many bytes
//! came, in how many reads, and how fast from the first byte on.

#![no_std]
#![no_main]

use user::{Args, println, read, time};

#[unsafe(no_mangle)]
fn main(_args: Args) -> i32 {
    let mut buf = [0u8; 4096];
    let (mut bytes, mut reads, mut first) = (0u64, 0u64, 0u64);
    loop {
        let n = read(0, &mut buf);
        if n <= 0 {
            break;
        }
        if reads == 0 {
            first = time(); // `time` counts 10 million a second
        }
        bytes += n as u64;
        reads += 1;
    }
    let t = (time() - first).max(1);
    println!("consumer: {bytes} bytes in {reads} reads");
    if bytes >= 1 << 20 {
        // bytes / (t / 10^7 s) / 10^6, with one decimal
        let tenths = bytes * 100 / t;
        let ms = t / 10_000;
        println!("consumer: {ms} ms, {}.{} MB/s", tenths / 10, tenths % 10);
    }
    0
}
