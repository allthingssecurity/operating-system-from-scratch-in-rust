# Chapter 5: Many tasks

dunlin's code is in `code/dunlin/` at tag `ch05`: the new kernel modules `task.rs` (a task, its context and the
`switch` assembly), `sched.rs` (the run queue, `yield_now`, preemption on the tick, block and wake), `lock.rs` (a spin
lock on an atomic swap, with `lock_irq` for data a trap handler shares) and `demos.rs` (the chapter's runs); a 10 ms
tick in `timer.rs`; a key queue and `wait` in `keyboard.rs`; a console lock in `print.rs`; interrupts off inside the
heap in `heap.rs`; `interrupts_off` and `restore_interrupts` in `trap.rs`; four new self-tests. Machine: the reader's
Mac or Linux machine with QEMU and the Rust toolchain from chapter 1. One CPU (`-smp 1`) throughout.

In `code/dunlin`:

- `cargo run --features demo-one-thing`: one long job (the primes below 300,000), keys answered only after it.
- `cargo run --features demo-ab`: two tasks take turns by hand: `A 1`, `B 1`, `A 2`, ...
- `cargo run --features demo-hog`: a task that never yields freezes the others (stop QEMU with Ctrl-A then X).
- `cargo run --features demo-hog,preempt`: the same with preemption; A and B finish.
- `cargo run --features fairness`: three busy tasks for two seconds and the table of their turns and time.
- `cargo run --features switch-cost`: 100,000 yields alone, then 100,000 to another task and back, timed.
- `cargo run --features demo-race`: two tasks add to a counter a million times each, without and with a lock.
- `cargo run --features demo-deadlock`: two locks taken in opposite orders: it hangs (Ctrl-A then X).
- `cargo run --features demo-deadlock,lock-order`: the same with one order: it finishes.
- `cargo run`: the long job and a task that sleeps until a key arrives; type a few keys.
- `../ch02-printing/test.sh`: the self-tests, now nineteen, PASS.

`run.sh`, for verifiers: every run above, checked, with two keys typed by the script (`h` at 1 s, `i` at 2 s) for
the first and the last, the two hanging runs stopped by the watchdog after `HANG_TIMEOUT` seconds (5), every other
boot after `QEMU_TIMEOUT` (30, `code/lab/env.sh`), and the switch-cost run booted `COST_RUNS` times (default 5).
Prints `ch05: OK` at the end.

Outputs: `results/raw/ch05-run-mac.txt`, `ch05-switch-cost-mac.txt` (median and spread),
`ch05-race-fairness-mac.txt` (five race runs, three fairness runs), `ch05-disassembly-mac.txt`,
`warstories-ch05.md`.
