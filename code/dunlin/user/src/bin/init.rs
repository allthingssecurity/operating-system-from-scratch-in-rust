//! init: process 1, the first program dunlin starts. It starts the
//! others: each with fork, then exec in the child, then wait.

#![no_std]
#![no_main]

use user::{Args, exec, exit, fork, getpid, println, wait};

#[unsafe(no_mangle)]
fn main(_args: Args) -> i32 {
    println!("init: I am pid {}", getpid());
    // A child that becomes another program, with arguments.
    let pid = fork();
    if pid == 0 {
        exec(c"args", &[c"args", c"hello", c"from", c"init"]);
        exit(127); // only if exec failed
    }
    println!("init: fork gave me child {pid}");
    show(wait());
    // A child that stays init's copy and ends with a code.
    if fork() == 0 {
        exit(42);
    }
    show(wait());
    // A program that is not there: exec fails and returns.
    if fork() == 0 {
        let err = exec(c"nosuch", &[c"nosuch"]);
        println!("child: exec of nosuch failed: {err}");
        exit(1);
    }
    show(wait());
    // Three generations.
    if fork() == 0 {
        exec(c"tree", &[c"tree", c"3"]);
        exit(127);
    }
    show(wait());
    // No children left: wait says so (-10) instead of sleeping.
    show(wait());
    0
}

fn show(result: Result<(isize, i32), isize>) {
    match result {
        Ok((pid, code)) => println!("init: child {pid} exited, code {code}"),
        Err(err) => println!("init: wait failed: {err}"),
    }
}
