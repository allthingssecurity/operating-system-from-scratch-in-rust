//! nothing: a program that ends at once, with code 0.

#![no_std]
#![no_main]

use user::Args;

#[unsafe(no_mangle)]
fn main(_args: Args) -> i32 {
    0
}
