//! args: print the arguments the program was started with.

#![no_std]
#![no_main]

use user::{Args, getpid, println};

#[unsafe(no_mangle)]
fn main(args: Args) -> i32 {
    println!("args: pid {}, argc = {}", getpid(), args.len());
    for i in 0..args.len() {
        println!("args: argv[{i}] = \"{}\"", args.get(i));
    }
    0
}
