# Chapter 3: Interrupts

dunlin's code is in `code/dunlin/` at tag `ch03`: the new kernel modules `csr.rs` (CSR access), `trap.rs` (the trap
entry, the trap frame, the handler, the fault report and the trap-cost loop), `sbi.rs` (the firmware's `set_timer`),
`timer.rs` (the `time` CSR and the tick), `plic.rs` and `keyboard.rs` (a key press as an external interrupt), two
methods added to `uart.rs`, a new `kmain`, and two new self-tests. Machine: the reader's Mac or Linux machine with
QEMU and the Rust toolchain from chapter 1.

In `code/dunlin`:

- `cargo run`: a tick every second for five seconds; keys you type are printed back; QEMU exits with 0.
- `cargo run --features demo-bad-access`: a read of the firmware's memory, reported (scause, sepc, stval), exit 1.
- `cargo run --features demo-bad-instruction`: chapter 2's `unimp`, now reported as an illegal instruction, exit 1.
- `cargo run --features trap-cost`: a million `ebreak` traps and a million empty calls, timed with `time`.
- `../ch02-printing/test.sh`: the self-tests, now seven, PASS.

`run.sh`, for verifiers: every run above, checked, with two keys typed by the script (`h` at 2.5 s, `i` and Enter at
3.5 s) and the trap-cost run booted `COST_RUNS` times (default 5). Every boot is stopped after `QEMU_TIMEOUT` seconds
(30, `code/lab/env.sh`) if dunlin does not end QEMU itself. Prints `ch03: OK` at the end.

To find the instruction behind a reported `sepc`: `riscv64-elf-gdb -batch -ex 'info line *0xADDRESS'
target/riscv64gc-unknown-none-elf/debug/dunlin` (on Linux `gdb-multiarch`; on a Mac also
`lldb --batch -o 'image lookup --address 0xADDRESS' ...`).

Outputs: `results/raw/ch03-run-mac.txt`, `ch03-trap-cost-mac.txt`, `ch03-tick-lateness-mac.txt`,
`ch03-sepc-lookup-mac.txt`.
