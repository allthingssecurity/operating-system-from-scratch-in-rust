# War stories, chapter 2

## 1. The backtrace that stopped in core
**What happened.** The first LLDB session on the deliberate bug stopped at the panic handler as planned, but `bt`
listed only three frames: our handler, `core::panicking::panic_fmt` and `core::panicking::panic_bounds_check`.
`frame select 3` answered "Frame index (3) out of range". The function with the bug, and kmain, were missing.
**Evidence.** results/raw/ch02-debugger-mac.txt, second section. gdb 18.1 on the same file printed all six frames.
**Cause.** Chapter 1's linker script discarded `.eh_frame`, the tables that say, for each function, where it saved
its caller's return address. LLDB needs them to step from `panic_bounds_check` (in the prebuilt `core`) back to our
code. With `.eh_frame` kept, LLDB lists all frames: same session, first section. Chapter 2 changes linker.ld.

## 2. A rejected instruction does not hang: dunlin starts over
**What happened.** I expected `unimp` to stop the machine silently. Instead the console filled with the banner:
6,118 copies in 2 seconds, 17,572 in 5.
**Evidence.** results/raw/ch02-bad-instruction-mac.txt: gdb's breakpoint at 0x8020_0000 is hit a second time after
the first two lines print.
**Cause.** The CPU hands the instruction to the firmware, which sends it on to an address it set up before jumping
to us: 0x8020_0000. (Details in research/notes-ch02.md; the chapter that teaches this mechanism explains it.)

## 3. Clippy found the deliberate bug
`cargo clippy` flagged the `for bit in 0..=LSR_BITS.len()` loop (`needless_range_loop`), suggesting an iterator,
which could never index past the end. The demo keeps the loop with an `#[allow]` and a comment.

## 4. `cargo run` says nothing about the exit code
With the runner exiting 1, cargo 1.100.1 printed no error line and exited 1 itself. The chapter shows the code with
`echo "exit code: $?"`.
