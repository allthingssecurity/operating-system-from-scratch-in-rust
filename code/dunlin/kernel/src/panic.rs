//! What dunlin does when it panics: say what and where, then stop
//! QEMU with a failure code.

use crate::{finisher, println};
use core::panic::PanicInfo;

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    match info.location() {
        Some(at) => {
            println!("panic at {}:{}:{}", at.file(), at.line(), at.column())
        }
        None => println!("panic at an unknown place"),
    }
    println!("  {}", info.message());
    finisher::exit(1)
}
