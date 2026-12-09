# Chapter 11: Running real programs

Alpine's static busybox (unchanged) on dunlin, and the same busybox on Linux in the same QEMU.

- `get.sh` downloads busybox-static 1.38.0-r9 (Alpine v3.25, riscv64) and Debian 13's netboot Linux kernel
  6.12.117 into `code/lab/cache/` (one empty folder each, not in git), checks each SHA-256 and unpacks busybox.
- `session.sh PROFILE FEATURES LINE...` builds dunlin, makes a fresh disk with `/bin/busybox` and one hard link per
  name in `links.txt` in `/usr/bin` (`NO_LINKS=1`: none, so init starts chapter 9's `dsh`), boots it and types each
  LINE after a prompt (`dunlin$ ` or busybox sh's `~ # `). `PREPARE_ONLY=1` stops after the disk is made.
- `run.sh` repeats every run the chapter quotes and ends with `ch11: OK`: the `demo-no-auxv` and `demo-no-linux`
  walls, the `sys` and `proc` traces, a session, vi and wget (port 8000 on this computer must be free), the
  self-tests, and `compare.py` for both systems (`COMPARE_RUNS`, default 5).
- `initramfs.py BUSYBOX OUT` makes Linux's initramfs; `compare.py linux|dunlin RUNS` boots one system RUNS times and
  times the boot and four commands.
- Section 11.1's wall is chapter 10's dunlin: `git checkout ch10`, then this chapter's `session.sh` with
  `NO_LINKS=1` and the line `busybox` (`results/raw/ch11-wall-mac.txt`).

To use busybox yourself: `./get.sh`, then `PREPARE_ONLY=1 ./session.sh debug ""`, then `cargo run` in
`code/dunlin/`. `exit` at `~ # ` stops the machine. Host tests: `cargo test -p elf --target $(rustc -vV | sed -n
's/^host: //p')` (four tests).

Machine: your own Mac or Linux machine, with QEMU, the Rust toolchain from chapter 1 and Python 3. dunlin's code is
in `code/dunlin/`, at tag `ch11`.
