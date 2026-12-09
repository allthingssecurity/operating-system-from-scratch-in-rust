//! The PLIC: the switchboard between the devices and the CPU. We use
//! one line of it, the UART's, for the CPU in supervisor mode.

use crate::csr;

/// QEMU hw/riscv/virt.c and include/hw/riscv/virt.h (v10.1.3).
const PLIC: usize = 0x0c00_0000;
pub const UART0_IRQ: usize = 10;

/// The PLIC's numbers for "CPU 0, supervisor mode" (QEMU's device
/// tree lists CPU 0's machine-mode slot first, then this one).
const S_MODE_CPU0: usize = 1;
const PRIORITY: usize = PLIC; // + 4 * source
const ENABLE: usize = PLIC + 0x2000 + 0x80 * S_MODE_CPU0;
const THRESHOLD: usize = PLIC + 0x20_0000 + 0x1000 * S_MODE_CPU0;
const CLAIM: usize = THRESHOLD + 4;

/// sie bit 9, SEIE: let external interrupts in (privileged spec).
const SEIE: usize = 1 << 9;

fn write(addr: usize, value: u32) {
    // SAFETY: every address above is a 32-bit PLIC register (virt.h).
    unsafe { (addr as *mut u32).write_volatile(value) };
}

fn read(addr: usize) -> u32 {
    // SAFETY: as in `write`.
    unsafe { (addr as *const u32).read_volatile() }
}

/// Route device interrupt `source` to us.
pub fn enable(source: usize) {
    write(PRIORITY + 4 * source, 1); // 0 would mean "never"
    write(ENABLE, read(ENABLE) | 1 << source); // sources 0 to 31
    write(THRESHOLD, 0); // pass every priority above 0
    csr::set!("sie", SEIE); // SAFETY: external traps reach trap_handler
}

/// Which source is interrupting? 0 means none (any more).
pub fn claim() -> usize {
    read(CLAIM) as usize
}

/// We have dealt with `source`; it may interrupt again.
pub fn complete(source: usize) {
    write(CLAIM, source as u32);
}
