# Chapter 1: What happens when you press power

dunlin's code for this chapter is in `code/dunlin/` at tag `ch01`: the kernel crate `dunlin`
(`kernel/src/main.rs`, `kernel/linker.ld`, `kernel/build.rs`) and the workspace's
`.cargo/config.toml`, whose runner boots the program in QEMU.

The chapter itself needs only QEMU, rustup and the RISC-V target: in `code/dunlin`, `cargo run` prints the
firmware's banner and then `hello`, and QEMU exits by itself.

This folder is for verifiers:

- `run.sh` builds dunlin, boots it in QEMU (`-machine virt -nographic -bios default -m 128M -smp 1`, stopped
  after 30 s if it hangs), prints the run and checks that the last line matches `expected.txt` and that QEMU
  exited by itself. Machine: your Mac or Linux machine, with QEMU and Rust installed.
- `expected.txt`: the last line of the run, `hello`.

The outputs the chapter quotes are in `results/raw/ch01-run-mac.txt`, `ch01-debugger-mac.txt` (LLDB and
riscv64-elf-gdb stepping `_start`) and `ch01-crash-mac.txt` (a panic: the banner, then silence).
