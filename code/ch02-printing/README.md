# Chapter 2: Printing anything, and crashing loudly

dunlin's code is in `code/dunlin/` at tag `ch02`. This folder holds the chapter's scripts. They need the reader's
Mac or Linux machine with QEMU and the Rust toolchain from chapter 1, and run from any folder.

- `test.sh [FEATURE]`: builds dunlin with `--features selftest` (plus FEATURE, if given), boots it in QEMU, prints
  dunlin's lines and turns QEMU's exit code into `PASS` or `FAIL`. Exit status 0 on PASS. QEMU is stopped after
  `QEMU_TIMEOUT` seconds (30, from `code/lab/env.sh`) if dunlin never reports.
  - `test.sh`: the five self-tests, PASS.
  - `test.sh demo-bug`: the chapter's off-by-one bug panics first, FAIL (exit code 1).
  - `QEMU_TIMEOUT=5 test.sh demo-bad-instruction`: dunlin restarts forever, FAIL by timeout.
- `run.sh`: for verifiers, every run the chapter quotes, checked: the normal boot (exit code 0), the bug (1),
  `test.sh` (PASS) and `test.sh demo-bug` (FAIL). Prints `ch02: OK` at the end.

The debugger session (two terminals, in `code/dunlin`):

```
cargo run --features demo-bug -- -s -S                     # terminal 1: QEMU waits
lldb target/riscv64gc-unknown-none-elf/debug/dunlin        # terminal 2, on a Mac
(lldb) gdb-remote 1234
(lldb) breakpoint set --func-regex rust_begin_unwind
(lldb) continue
(lldb) bt
(lldb) frame select 3
(lldb) frame variable bit
```

With gdb (`riscv64-elf-gdb` on a Mac, `gdb-multiarch` on Linux): `target remote :1234`,
`break dunlin::panic::panic`, `continue`, `backtrace`, `frame 3`, `print bit`.

Outputs: `results/raw/ch02-run-mac.txt`, `ch02-test-mac.txt`, `ch02-debugger-mac.txt`,
`ch02-bad-instruction-mac.txt`, `ch02-uart-spins-mac.txt`.
