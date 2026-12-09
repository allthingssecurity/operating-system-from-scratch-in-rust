# Chapter 7: Processes

dunlin's code is in `code/dunlin/` at tag `ch07`: two new crates, `elf/` (reading an ELF file's header and program
headers; pure logic, tested on your computer) and `user/` (the user library `src/lib.rs`, with system calls by
Linux's numbers, `println!` and the start code that reads argc and argv, and five programs in `src/bin/`: `init`,
`args`, `tree`, `nothing`, `cost`, all linked at `0x4000_0000` by `user.ld`); the kernel's `build.rs` builds them
into `target/user/`, and the new kernel modules `files.rs` (their files, inside the kernel image), `exec.rs` (the
loader and the new stack), `space.rs` (copy, free, read and write an address space) and `process.rs` (the process
table, fork, exec, exit, wait); `clone`, `execve`, `wait4` and `getppid` in `syscall.rs`; reused task slots in
`sched.rs`; three new self-tests. Machine: the reader's Mac or Linux machine with QEMU and the Rust toolchain from
chapter 1.

In `code/dunlin`:

- `cargo run`: the kernel starts `init` as PID 1; it starts `args` with arguments, a child that exits with 42, an
  `exec` of a missing file, and `tree 3`; at the end, the free-frame count before and after.
- `DUNLIN_TRACE=exec,proc cargo run`: the same, with the loader's view of each file and a line per fork, exec, exit
  and wait.
- `cargo run --release --features fork-cost`: the kernel starts `cost` instead, which times 1,000 rounds of
  fork+exit+wait and 1,000 of fork+exec+exit+wait.
- `cargo test -p elf --target $(rustc -vV | sed -n 's/^host: //p')`: the ELF reader's three tests, on your computer.
- `xxd -l 64 target/user/riscv64gc-unknown-none-elf/debug/init`: the ELF header of `init` (after a `cargo build`).
- `../ch02-printing/test.sh`: the self-tests, now 25, PASS.
- Chapter 6's two `hello` programs are still there: `cargo run --features hello-user`.

`run.sh`, for verifiers: every run above, checked (exit codes, the `args` and `tree` lines, and that every frame
missing after `init` is one the heap took), every boot cut off after `QEMU_TIMEOUT` (30 s, `code/lab/env.sh`), and
the fork-cost run booted `COST_RUNS` times (default 5) in each build. Prints `ch07: OK` at the end.

Outputs: `results/raw/ch07-run-mac.txt`, `ch07-fork-cost-mac.txt` (median and spread), `warstories-ch07.md`.
