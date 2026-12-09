//! The serial port: QEMU's `virt` machine has one NS16550A UART.

use core::fmt;

/// Where the UART answers. QEMU hw/riscv/virt.c (v10.1.3): `VIRT_UART0`.
pub const UART0: usize = 0x1000_0000;

/// Offsets of the two device registers we use (NS16550A data sheet).
const THR: usize = 0; // transmit holding register: write a byte here
const RBR: usize = 0; // receive buffer register: read a byte here
const IER: usize = 1; // interrupt enable register
const LSR: usize = 5; // line status register: read-only flags

/// IER bit 0: interrupt when a received byte is waiting.
const IER_RECEIVED: u8 = 1 << 0;
/// LSR bit 0, "data ready": a received byte is waiting in RBR.
const LSR_DATA_READY: u8 = 1 << 0;

/// LSR bit 5, "transmit holding register empty": the UART can take
/// another byte.
pub const LSR_THR_EMPTY: u8 = 1 << 5;

/// A handle on the UART at `base`. It holds only the address: the
/// state (is a byte still going out?) lives in the device itself.
pub struct Uart {
    base: usize,
}

impl Uart {
    pub const fn new(base: usize) -> Uart {
        Uart { base }
    }

    /// Read the line status register.
    pub fn line_status(&self) -> u8 {
        // SAFETY: base + LSR is the UART's status register (virt.c);
        // reading it has no side effect we rely on.
        unsafe { ((self.base + LSR) as *const u8).read_volatile() }
    }

    /// Send one byte: wait until the UART is ready, then hand it over.
    pub fn put(&mut self, byte: u8) {
        while self.line_status() & LSR_THR_EMPTY == 0 {
            core::hint::spin_loop();
        }
        // SAFETY: base + THR is the UART's transmit register, and
        // LSR said it is empty, so this byte will not overwrite one
        // that has not gone out yet.
        unsafe { ((self.base + THR) as *mut u8).write_volatile(byte) };
    }

    /// Take one received byte, if one is waiting.
    pub fn get(&mut self) -> Option<u8> {
        if self.line_status() & LSR_DATA_READY == 0 {
            return None;
        }
        // SAFETY: base + RBR is the receive register (virt.c), and LSR
        // said a byte is waiting; reading it takes the byte out.
        Some(unsafe { ((self.base + RBR) as *const u8).read_volatile() })
    }

    /// Ask the UART to raise its interrupt line when a byte arrives.
    pub fn enable_receive_interrupt(&mut self) {
        // SAFETY: base + IER is the interrupt enable register; bit 0
        // asks for "received data" interrupts and nothing else.
        unsafe { ((self.base + IER) as *mut u8).write_volatile(IER_RECEIVED) };
    }
}

impl fmt::Write for Uart {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for byte in s.bytes() {
            if byte == b'\n' {
                // The terminal needs "carriage return" to go back to
                // column 0; OpenSBI sends "\r\n" too.
                self.put(b'\r');
            }
            self.put(byte);
        }
        Ok(())
    }
}
