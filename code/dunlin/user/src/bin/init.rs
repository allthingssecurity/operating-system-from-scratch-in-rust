//! init: process 1, the first program dunlin starts. Chapter 8: it
//! runs programs from /bin on the disk, one after the other, each
//! with fork, then exec in the child, then wait.

#![no_std]
#![no_main]

use core::ffi::CStr;
use user::{Args, exec, exit, fork, println, wait};

#[unsafe(no_mangle)]
fn main(_args: Args) -> i32 {
    run(c"/bin/ls", &[c"ls", c"/"]);
    run(c"/bin/ls", &[c"ls", c"/bin"]);
    run(c"/bin/cat", &[c"cat", c"/hello.txt"]);
    run(c"/bin/note", &[c"note"]);
    run(c"/bin/cat", &[c"cat", c"/notes.txt"]);
    0
}

/// Start `path` with `args` in a child, and wait for it to end.
fn run(path: &CStr, args: &[&CStr]) {
    let shown = args.iter().map(|a| a.to_str().unwrap_or("?"));
    let mut line = user::Line::new();
    for (i, a) in shown.enumerate() {
        let _ = core::fmt::Write::write_str(
            &mut line,
            if i == 0 { "" } else { " " },
        );
        let _ = core::fmt::Write::write_str(&mut line, a);
    }
    println!("init: {}", line.as_str());
    if fork() == 0 {
        let err = exec(path, args);
        println!("init: exec {} failed: {err}", path.to_str().unwrap_or("?"));
        exit(127);
    }
    match wait() {
        Ok((_, 0)) => {}
        Ok((pid, code)) => println!("init: child {pid} exited, code {code}"),
        Err(err) => println!("init: wait failed: {err}"),
    }
}
