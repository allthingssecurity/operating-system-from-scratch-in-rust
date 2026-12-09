# War stories, chapter 8

Mac (Apple M4 Pro, macOS 27.2.1), QEMU 10.1.3 (Homebrew, OpenSBI v1.5.1), rustc 1.100.1, 2026-12-08.

## Writes cost twice as much as reads, and the reason is a feature we refused

What happened: the first `disk-cost` run gave 284 time counts per 4 KiB read and 590 per 4 KiB write. Nothing in
dunlin's driver differs between the two except the direction of one descriptor.

Evidence: the same kernel, the same image, with `-drive ...,cache=unsafe` added: writes 353 counts per request, reads
unchanged. Five runs of each (`results/raw/ch08-disk-cost-mac.txt`): 589 against 351 counts per write, medians.

Cause, proved in QEMU's source at 10.1.3 (`research/notes-ch08.md`): dunlin accepts neither `VIRTIO_BLK_F_FLUSH`
(bit 9) nor `VIRTIO_BLK_F_CONFIG_WCE` (bit 11). `virtio_blk_set_status` then turns the backend's write cache off,
`block-backend.c` adds `BDRV_REQ_FUA` to every write, and `file-posix.c` follows each FUA write with a flush, which
is `fdatasync` on the image file. `cache=unsafe` drops the flush. So the "simple" driver that accepts no features is
also the one whose every write is synced on the Mac, which is the safe default, at about 24 microseconds a write.

## `$QEMU_FLAGS` is one word in zsh

What happened: timing a boot by hand with `source ../lab/env.sh; $QEMU $QEMU_FLAGS ...` in the Mac's own shell
(zsh) made QEMU print `-machine virt -nographic -bios default -m 128M -smp 1: invalid option`.

Cause: zsh does not split an unquoted variable into words; bash does. The book's scripts are bash
(`#!/usr/bin/env bash`), so they are fine; by hand, run them with `bash -c '...'` or type the flags out.
