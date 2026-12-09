//! tree N: N generations of processes, each the child of the one
//! before; each prints its id and its parent's, and waits for its
//! child.

#![no_std]
#![no_main]

use user::{Args, fork, getpid, getppid, println, wait};

#[unsafe(no_mangle)]
fn main(args: Args) -> i32 {
    let levels: i32 = args.get(1).parse().unwrap_or(1);
    let mut level = 1;
    loop {
        println!(
            "tree: pid {}, parent {}, level {level}",
            getpid(),
            getppid()
        );
        if level == levels || fork() != 0 {
            break; // the last level, or a parent
        }
        level += 1; // the child: one level down
    }
    if level < levels {
        let (pid, code) = wait().unwrap();
        println!("tree: pid {} waited for {pid}: code {code}", getpid());
    }
    level // the exit code: which level this was
}
