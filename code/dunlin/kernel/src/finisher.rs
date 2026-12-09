//! QEMU's test finisher: a `virt` device that ends QEMU with an exit
//! code we choose.

/// Where it answers. QEMU hw/riscv/virt.c (v10.1.3): `VIRT_TEST`.
const TEST: usize = 0x10_0000;

/// QEMU include/hw/misc/sifive_test.h: the low 16 bits say pass or
/// fail; for a fail, the high 16 bits are QEMU's exit code.
const PASS: u32 = 0x5555;
const FAIL: u32 = 0x3333;

/// The 32-bit value that makes QEMU exit with `code` (0 = success).
pub const fn encode(code: u16) -> u32 {
    if code == 0 {
        PASS
    } else {
        (code as u32) << 16 | FAIL
    }
}

/// End the machine: QEMU exits with `code`.
pub fn exit(code: u16) -> ! {
    // SAFETY: TEST is the test finisher's register (virt.c). QEMU
    // accepts 2- and 4-byte writes there (hw/misc/sifive_test.c).
    unsafe { (TEST as *mut u32).write_volatile(encode(code)) };
    // QEMU stops the CPU after the write; the loop is for the compiler,
    // which needs to know this function never returns.
    loop {
        core::hint::spin_loop();
    }
}
