//! `print!` and `println!`, rebuilt on the UART.

use crate::lock::SpinLock;
use crate::uart::{UART0, Uart};
use core::fmt::{self, Write};

/// One line at a time: a task must not be stopped halfway through a
/// line while another prints. Trap handlers print too (a fault
/// report), so it is taken with interrupts off.
static CONSOLE: SpinLock<Uart> = SpinLock::new(Uart::new(UART0));

/// What `print!` expands to: format `args` straight into the UART.
pub fn _print(args: fmt::Arguments) {
    // Writing to the UART never fails (write_str always returns Ok).
    let _ = CONSOLE.lock_irq().write_fmt(args);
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
