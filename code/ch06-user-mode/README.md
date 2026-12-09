# Chapter 6: User mode and system calls

dunlin's code is in `code/dunlin/` at tag `ch06`: the new kernel modules `user.rs` (a page table per program, the
first `sret` into U-mode, killing a program that breaks a rule, and the checked read of a program's memory),
`syscall.rs` (the four system calls, with Linux's RISC-V numbers: write 64, exit 93, sched_yield 124, getpid 172),
`programs.rs` (the user programs, in their own `.user` section) and `trace.rs` (the `DUNLIN_TRACE` switch); the
`.user` section in `linker.ld`; `sscratch` and an `sstatus` slot in `trap_entry` and the system-call and kill
branches in `trap.rs`; the U bit in `paging.rs`; a page table per task in `task.rs` and `sched.rs`; the chapter's
runs in `demos.rs`; three new self-tests. Machine: the reader's Mac or Linux machine with QEMU and the Rust toolchain
from chapter 1. One CPU (`-smp 1`) throughout.

In `code/dunlin`:

- `cargo run --features demo-kernel-bug`: a kernel task's wild store panics the kernel; every task dies with it.
- `cargo run --features demo-irq-off`: a kernel task turns interrupts off and loops: it hangs (Ctrl-A then X).
- `DUNLIN_TRACE=sys cargo run`: two copies of the `hello` program, their page tables, every system call traced.
- `DUNLIN_TRACE=sys cargo run --features demo-bad-pointer`: four bad writes, each refused with an error.
- `cargo run --features demo-protect`: `wild` and `csr` are killed, `spin` is preempted, `steady` finishes.
- `cargo run --features syscall-cost`: a million `getpid` calls from U-mode, then chapter 3's trap cost.
- `cargo run --features primes-and-keys`: chapter 5's `cargo run` (primes and keys).
- `../ch02-printing/test.sh`: the self-tests, now twenty-two, PASS.

`DUNLIN_TRACE` is read when dunlin is compiled, so changing it rebuilds the kernel.

`run.sh`, for verifiers: every run above except chapter 5's primes and keys, checked; the hanging run stopped by the watchdog after
`HANG_TIMEOUT` seconds (5), every other boot after `QEMU_TIMEOUT` (30, `code/lab/env.sh`), and the syscall-cost
run booted `COST_RUNS` times (default 5). Prints `ch06: OK` at the end.

Outputs: `results/raw/ch06-run-mac.txt`, `ch06-syscall-cost-mac.txt` (median and spread), `warstories-ch06.md`.
