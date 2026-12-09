//! note: add a line to /notes.txt (made if it is not there), saying
//! how many lines the file had before: "note 1", "note 2", ...

#![no_std]
#![no_main]

use core::fmt::Write;
use user::{Args, Line, O_APPEND, O_CREAT, O_RDWR, close, open, println};
use user::{read, write};

#[unsafe(no_mangle)]
fn main(_args: Args) -> i32 {
    let fd = open(c"/notes.txt", O_RDWR | O_CREAT | O_APPEND);
    if fd < 0 {
        println!("note: /notes.txt: error {fd}");
        return 1;
    }
    let fd = fd as usize;
    // Count the lines already there.
    let mut lines = 0;
    let mut buf = [0u8; 512];
    loop {
        let n = read(fd, &mut buf);
        if n <= 0 {
            break;
        }
        lines += buf[..n as usize].iter().filter(|&&c| c == b'\n').count();
    }
    // O_APPEND: the write goes to the end, wherever the offset is.
    let mut line = Line::new();
    let _ = writeln!(line, "note {}", lines + 1);
    let n = write(fd, line.as_bytes());
    close(fd);
    println!("note: /notes.txt had {lines} lines; wrote {n} bytes");
    0
}
