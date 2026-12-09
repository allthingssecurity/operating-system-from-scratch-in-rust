# War stories, chapter 11 (Apple silicon Mac, macOS 27.2.1, QEMU 10.1.3, Rust 1.100.1, 2026-12-08)

## The second refusal: a segment with no memory
Allowing ELF type 3 was not enough. Chapter 7's parser then said `FileBiggerThanMemory(0)`
(`ch11-wall-attributes-mac.txt`). Program header 0 of busybox is PT_RISCV_ATTRIBUTES (0x70000003): 0x78 bytes in the
file, memsz 0. The check "filesz <= memsz" was applied to every header; it only means something for LOAD. Fix: check
LOAD headers only.

## The load fault at 0xab0
With chapter 7's empty auxiliary vector (feature `demo-no-auxv`) busybox died at once: load page fault, sepc
0x40007936 (entry + 0x12a), stval 0xab0 (`ch11-wall2-mac.txt`). The section table puts `.rela.dyn` at 0xaa8: musl's
self-relocation found no AT_PHDR, took its base to be 0 and read its first relocation entry (second field, +8) at its
link-time address. Adding AT_PHDR = 0x4000_0040 fixed it.

## Plain busybox runs without brk; `busybox echo` does not
With none of linux.rs (feature `demo-no-linux`) `busybox` alone printed its whole help text after three ENOSYS lines
(96, 174, 29), but `busybox echo hello` said `echo: out of memory` after brk (214) and mmap (222) failed
(`ch11-wall3-mac.txt`). It also called setgid(-38) and setuid(-38): getgid's ENOSYS fed straight into the next call.

## sh's "can't fork: Invalid argument"
busybox's sh starts commands through musl's posix_spawn, which calls clone with flags 0x4111 (CLONE_VM | CLONE_VFORK
| SIGCHLD) and a new stack. Chapter 7's fork took only 17. dunlin now gives the child a copy with sp = the new stack;
posix_spawn's error pipe is close-on-exec, so close-on-exec had to exist first.

## Default PATH found dunlin's ls
Started with no environment, busybox sh used its built-in PATH `/sbin:/usr/sbin:/bin:/usr/bin`, so `ls` ran dunlin's
chapter 8 `/bin/ls`. init now passes `PATH=/usr/bin:/bin`.

## env.sh's busybox URL
`code/lab/env.sh` builds `BUSYBOX_APK` from `v$ALPINE` while `ALPINE` is already `v3.25`: the URL has `vv3.25` and
returns 404. `get.sh` spells the URL out instead (reported to the lead).

## No disk for Linux
Debian's netboot kernel has virtio_blk as a module, and its netboot initrd.gz (43.5 MB, checked) carries no
virtio_blk.ko or ext4.ko. The comparison's file rows therefore run on Linux's initramfs (RAM); the chapter says so.
