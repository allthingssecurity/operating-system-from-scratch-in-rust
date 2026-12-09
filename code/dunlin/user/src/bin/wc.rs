//! wc: count the lines, words and bytes of standard input.

#![no_std]
#![no_main]

use user::{Args, println, read};

#[unsafe(no_mangle)]
fn main(_args: Args) -> i32 {
    let (mut lines, mut words, mut bytes) = (0, 0, 0);
    let mut in_word = false;
    let mut buf = [0u8; 4096];
    loop {
        let n = read(0, &mut buf);
        if n <= 0 {
            break; // 0: the end (every writer has closed)
        }
        for &b in &buf[..n as usize] {
            bytes += 1;
            if b == b'\n' {
                lines += 1;
            }
            let space = matches!(b, b' ' | b'\n' | b'\t');
            if !space && !in_word {
                words += 1;
            }
            in_word = !space;
        }
    }
    println!("{lines:7} {words:7} {bytes:7}");
    0
}
