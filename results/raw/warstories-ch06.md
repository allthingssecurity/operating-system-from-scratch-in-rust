# War stories, chapter 6

## The first user program jumped to the top of its own stack

Mac, QEMU 10.1.3, 2026-12-08. The first `cargo run` with two `hello` programs killed both at once:

```
user: task 1 (hello) killed: instruction page fault (scause 12)
  sepc  = 0x40100000  stval = 0x40100000
```

`0x4010_0000` is `STACK_TOP`, the value `user::enter` puts in the fake trap frame's `sp` slot, not its `sepc`. The
frame went to the top 272 bytes of the task's kernel stack, where every trap from U-mode puts it. But `enter` was
itself running on that stack, called from `task_start`, whose frame and `enter`'s own locals (the `TrapFrame`
being copied) sat in those same top bytes. Writing the frame overwrote the data it was copied from, and
`trap_return` loaded a mix: `sepc` came out as the stack top. Fix: a user task's first context starts 272 bytes
below the top of its stack (`Task::new_user`), so those bytes belong to the trap frame alone.

## A constant the program could not read

Mac, QEMU 10.1.3, 2026-12-08. A version of `hello` that built its line on its own stack (`let mut line = HELLO;`
and a digit written into it) was killed at its 25th instruction:

```
user: task 1 (hello) killed: load page fault (scause 13)
  sepc  = 0x4000003a  stval = 0x3fffae80
```

gdb's disassembly of the debug build showed the copy: LLVM did not read the static `HELLO` (inside `.user`); it
loaded the bytes as 8-byte constants with `auipc a1, 0xffffb; addi a1, a1, -434; ld a1, 0(a1)`, from an unnamed
constant pool at `0x8020_de80` in the kernel's `.rodata`. In the program's copy at `0x4000_0000` the same
pc-relative offset lands at `0x3fff_ae80`, below the program's pages. The fault was the protection of this chapter
working on our own mistake. Fix: the programs write constant text straight from `.user` and build nothing from
constants on the stack; the module comment of `programs.rs` says why.

## An empty trace switch doubled the cost of a system call

Mac, QEMU 10.1.3, 2026-12-08. The first `run.sh` measured a million `getpid` calls at 18.1 to 18.9 million time
counts; by hand, `cargo run --features syscall-cost` gave 9.0 million. The script built every kernel with
`DUNLIN_TRACE=${3:-}`, which sets the variable to the empty string when no trace is asked for. `option_env!` then
returns `Some("")`, not `None`, and every system call ran `trace::on("sys")`: a `split(',')` over the empty string
and a comparison, in a debug build, about 900 ns each. Fix: `run.sh` sets the variable only when a trace is wanted
(`env ${3:+DUNLIN_TRACE=$3} cargo build`).
