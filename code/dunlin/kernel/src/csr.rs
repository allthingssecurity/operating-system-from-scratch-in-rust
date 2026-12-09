//! Reading and writing control and status registers (CSRs). Each one
//! has a name the assembler knows (`sstatus`, `scause`, ...), and only
//! the instructions `csrr`, `csrw`, `csrs` and `csrc` can touch it.

/// Read a CSR: `read!("scause")`.
macro_rules! read {
    ($csr:literal) => {{
        let value: usize;
        // SAFETY: reading a supervisor CSR changes nothing.
        unsafe {
            core::arch::asm!(concat!("csrr {}, ", $csr), out(reg) value)
        };
        value
    }};
}

/// Write a whole CSR: `write!("stvec", address)`.
macro_rules! write {
    ($csr:literal, $value:expr) => {{
        let value: usize = $value;
        // SAFETY: every caller says why its value is right for this CSR.
        unsafe {
            core::arch::asm!(concat!("csrw ", $csr, ", {}"), in(reg) value)
        };
    }};
}

/// Set the bits of `mask` in a CSR, keep the others: `set!("sie", 1 << 5)`.
macro_rules! set {
    ($csr:literal, $mask:expr) => {{
        let mask: usize = $mask;
        // SAFETY: every caller says why turning these bits on is right.
        unsafe {
            core::arch::asm!(concat!("csrs ", $csr, ", {}"), in(reg) mask)
        };
    }};
}

pub(crate) use {read, set, write};
