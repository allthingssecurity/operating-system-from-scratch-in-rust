//! cost: started as the first process instead of init (dunlin's
//! `fork-cost` feature). Times ROUNDS rounds of starting a child and
//! waiting for it: first fork + exit + wait, then with exec as well.

#![no_std]
#![no_main]

use user::{Args, exec, exit, fork, println, time, wait};

const ROUNDS: u64 = 1000;

fn round(run_nothing: bool) {
    if fork() == 0 {
        if run_nothing {
            exec(c"nothing", &[c"nothing"]);
        }
        exit(0);
    }
    wait().unwrap();
}

#[unsafe(no_mangle)]
fn main(_args: Args) -> i32 {
    for (what, run_nothing) in
        [("fork+exit+wait", false), ("fork+exec+exit+wait", true)]
    {
        round(run_nothing); // once first, so the kernel's heap has grown
        let t0 = time();
        for _ in 0..ROUNDS {
            round(run_nothing);
        }
        let t = time() - t0;
        println!(
            "cost: {what}: {ROUNDS} rounds, {t} time counts, {} each",
            t / ROUNDS
        );
    }
    0
}
