# Chapter 4: Memory

dunlin's code for this chapter is in `code/dunlin/` at tag `ch04`: the new kernel modules `dtb.rs` (the RAM's
size from the device tree), `frame.rs` (4 KiB frames on a free list), `paging.rs` (Sv39 page tables), `heap.rs`
(the `#[global_allocator]`) and `memory.rs` (the three steps in order), plus page-aligned parts in `linker.ld`.

`run.sh` repeats every run the chapter quotes, on your Mac or Linux machine with QEMU and the Rust toolchain from
chapter 1:

1. `cargo run`: the RAM, the frames, the page tables, one address walked level by level, the heap; then chapter 3's
   five ticks. Exit code 0.
2. The same with `-m 256M`: the device tree reports 256 MiB.
3. `cargo run --features demo-write-code`: a store to dunlin's own code goes through before paging and is a store
   page fault after it. Exit code 1.
4. The self-tests (`code/ch02-printing/test.sh`): `selftest: 15 passed, 0 failed`.
5. `cargo run --features mem-cost`, five boots in a debug build and five in a release build (`COST_RUNS=N` to
   change): 100,000 frame and 100,000 `Box` allocations and frees, in `time` counts (100 ns each). Timings vary.

```
code/ch04-memory/run.sh        # from the repository's top folder; ends with "ch04: OK"
```

The device-tree text in the chapter comes from QEMU and `dtc` (Homebrew `dtc`, apt `device-tree-compiler`):

```
qemu-system-riscv64 -machine virt,dumpdtb=virt.dtb -m 128M -smp 1 -nographic -bios default
dtc -I dtb -O dts virt.dtb
```
