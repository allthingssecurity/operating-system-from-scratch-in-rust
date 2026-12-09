# Chapter 10 war stories

## The stack that grew into the card (2026-12-08, the Mac)

What happened: the first load run of the debug build crashed before the shell's first prompt:

```
main: starting /bin/init as pid 1; 32062 frames free
exception: store page fault (scause 15)
  sepc  = 0x80219f46  the instruction
  stval = 0x10000008025a660  the address or the bits it used
panic at kernel/src/trap.rs:130:9
  unhandled exception
```

Earlier debug runs of the same code (curl, fetch) had worked. `riscv64-elf-gdb -batch -ex 'info symbol 0x80219f46'`
on the debug kernel: `<dunlin::net_card::Queue>::post + 116`. The store went to a ring address with a stray high bit
(`0x1000_0000_8025_a660`; the ring frames are around `0x8025_a000`). No code writes the ring addresses after
`net_card::init`, so something had overwritten `CARD`.

Cause, proved: the boot stack (16 KiB, `linker.ld`) sits right after `.bss`, where `CARD` lives, and grows down
toward it. main (task 0) waits on that stack, and the tick and the card's interrupt call `net::poll` on whatever
stack is running. I filled the boot stack's lower part with a pattern at boot and counted the bytes the
`--features ping` run overwrote:

- 16 KiB stack, debug build: 16,384 bytes (all of it: an overflow);
- 128 KiB stack (to measure), debug build: 16,416 bytes;
- 128 KiB stack, release build: 8,464 bytes.

smoltcp's `poll` built without optimisation needs a little more than 16 KiB by itself. The fix: 64 KiB for the
boot stack (`linker.ld`) and for every task's stack (`task.rs`, `STACK_SIZE`). After it, five debug and five
release load runs of 200 requests each ran clean (`ch10-run-mac.txt`). The pattern-filling code was a temporary
measurement and is not in the snapshot.

## Port 8000 was taken (2026-12-08, the Mac)

`run.sh` refused to start: "port 8000 is in use on this computer". It was the Python web server from my own first
`fetch` test, left running in the background. `run.sh` checks both ports (8080 for QEMU's forwarding, 8000 for the
Mac's web server) before it boots anything. QEMU does not do that check for us: with a Python server already
listening on 127.0.0.1:8080, `qemu-system-riscv64 ... -netdev user,id=n,hostfwd=tcp::8080-:80` (QEMU 10.1.3) started
and printed no error (checked 2026-12-08), so a request to localhost:8080 could reach the wrong program.
