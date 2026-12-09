//! Keys typed in the terminal arrive at the UART; its interrupt brings
//! us here, and we print each one back.

use crate::println;
use crate::uart::{UART0, Uart};

/// The UART interrupted: read every byte it holds.
pub fn on_interrupt() {
    let mut uart = Uart::new(UART0);
    while let Some(byte) = uart.get() {
        if byte.is_ascii_graphic() {
            println!("key {byte:#04x} '{}'", byte as char);
        } else {
            println!("key {byte:#04x}");
        }
    }
}
