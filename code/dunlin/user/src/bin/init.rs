//! init: process 1, the first program dunlin starts. It starts the
//! shell and waits for it; when the shell ends, so does init.
//! Chapter 11: the shell is busybox's sh if the disk has it, with
//! busybox's names (/usr/bin) ahead of dunlin's own programs (/bin) on
//! its PATH; otherwise chapter 9's dsh.

#![no_std]
#![no_main]

use user::{Args, exec, exec_env, exit, fork, println, wait};

#[unsafe(no_mangle)]
fn main(_args: Args) -> i32 {
    if fork() == 0 {
        let env = [c"PATH=/usr/bin:/bin", c"HOME=/", c"TERM=vt100"];
        exec_env(c"/usr/bin/sh", &[c"sh"], &env);
        exec(c"/bin/dsh", &[c"dsh"]); // only if there is no busybox
        exit(127); // only if both execs failed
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
