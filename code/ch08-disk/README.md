# Chapter 8: A disk and a filesystem

dunlin's code is in `code/dunlin/` at tag `ch08`: the new kernel modules `virtio.rs` (the virtio block driver:
the slot scan, feature negotiation, one virtqueue, a read or write per request, woken by the disk's interrupt),
`files.rs` (now the filesystem on the disk: path lookup, read, create, write, truncate; chapter 7's table of
programs is gone) and `open.rs` (each process's open files and the system calls openat 56, close 57, getdents64
61, lseek 62, read 63, fstat 80, and write 64 to a file); a new crate `fs/` (the filesystem's layout, shared with
mkfs and tested on your computer); a `SleepLock` in `lock.rs`; the virtio slots mapped in `memory.rs`; the disk's
interrupt in `trap.rs`; exec reading `/bin` in `process.rs`; three user programs `ls`, `cat` and `note`, and a new
`init`; `files/hello.txt`; the disk flags in `.cargo/config.toml`; `build.rs` putting the programs in
`target/files/bin`; two new self-tests. The host tool `mkfs` is in `code/dunlin-host/` (its own workspace, built
for your computer). Machine: the reader's Mac or Linux machine with QEMU and the Rust toolchain from chapter 1.

`cargo run` now boots with the disk image `target/disk.img` (QEMU stops with an error if it is missing).

In `code/dunlin`:

- `printf 'hello from the Mac' | dd of=target/disk.img bs=1048576 conv=sync`: a raw 1 MiB disk image.
- `cargo run --features disk-demo` (twice): sector 0 as the Mac wrote it; sector 1 written, and found again by
  the next boot.
- `cargo build`, then in `code/dunlin-host`: `cargo run -- ../dunlin/target/disk.img ../dunlin/target/files`:
  mkfs makes an 8 MiB disk image with dunlin's filesystem from `target/files` (`files/` plus the programs in `bin/`).
- `cargo run` (twice): init runs `ls /`, `ls /bin`, `cat /hello.txt`, `note` and `cat /notes.txt`; the second boot
  finds the first boot's note.
- `DUNLIN_TRACE=fs,sys cargo run`: the same, with every path lookup and system call traced.
- `cargo test -p fs --target $(rustc -vV | sed -n 's/^host: //p')`: the layout's seven tests, on your computer.
- `../ch02-printing/test.sh`: the self-tests, now 27, PASS (they need no disk).

`run.sh`, for verifiers: every run above, checked, each boot cut off after `QEMU_TIMEOUT` (30 s,
`code/lab/env.sh`), then `--features disk-cost` on a 16 MiB scratch image (`target/cost.img`), `COST_RUNS` boots
(default 5) with QEMU's default cache and as many with `cache=unsafe`. Prints `ch08: OK` at the end. It overwrites
`target/disk.img`.

Outputs: `results/raw/ch08-run-mac.txt`, `ch08-disk-cost-mac.txt` (median and spread), `warstories-ch08.md`.
