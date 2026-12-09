//! `print!` and `println!`, rebuilt on the UART.

use crate::uart::{UART0, Uart};
use core::fmt::{self, Write};

/// What `print!` expands to: format `args` straight into the UART.
pub fn _print(args: fmt::Arguments) {
    // Writing to the UART never fails (write_str always returns Ok).
    let _ = Uart::new(UART0).write_fmt(args);
}

#[macro_export]
macro_rules! print {
    ($($arg:tt)*) => {
        $crate::print::_print(format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! println {
    () => {
        $crate::print!("\n")
    };
    ($($arg:tt)*) => {
        $crate::print!("{}\n", format_args!($($arg)*))
    };
}
