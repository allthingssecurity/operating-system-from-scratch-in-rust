//! Services of the firmware (OpenSBI), through the Supervisor Binary
//! Interface: a7 names the extension, a6 the function, a0.. the inputs.

/// The TIME extension, "TIME" in ASCII (SBI spec v3.0, chapter 6).
const TIME: usize = 0x5449_4D45;

/// Ask the firmware for a timer interrupt once `time` reaches `when`.
/// It also clears a timer interrupt that is already pending.
pub fn set_timer(when: u64) {
    // SAFETY: `ecall` jumps into the firmware, which reads a7, a6 and a0,
    // writes its answer to a0 and a1, and touches nothing else of ours.
    unsafe {
        core::arch::asm!(
            "ecall",
            in("a7") TIME,
            in("a6") 0usize, // function 0: sbi_set_timer
            inout("a0") when as usize => _,
            out("a1") _,
        );
    }
}
