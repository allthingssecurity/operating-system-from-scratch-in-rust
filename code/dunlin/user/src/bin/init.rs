//! init: process 1, the first program dunlin starts. It starts the
//! shell and waits for it; when the shell ends, so does init.

#![no_std]
#![no_main]

use user::{Args, exec, exit, fork, println, wait};

#[unsafe(no_mangle)]
fn main(_args: Args) -> i32 {
    if fork() == 0 {
        exec(c"/bin/dsh", &[c"dsh"]);
        exit(127); // only if exec failed
    }
    // Wait for every child: the shell, and any orphan given to us.
    let mut code = 0;
    while let Ok((pid, c)) = wait() {
        if pid == 2 {
            code = c;
        }
    }
    println!("init: the shell exited with code {code}");
    code
}
