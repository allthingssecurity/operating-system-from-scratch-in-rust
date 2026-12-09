#!/usr/bin/env python3
"""Make the initramfs that Linux boots for section 11.8: a cpio archive
(the "newc" format Linux unpacks into RAM at boot), gzip'd, holding the
same busybox dunlin runs and nothing else of ours:

  /bin/busybox      Alpine's busybox-static (get.sh)
  /init             a busybox sh script: the first program Linux runs
  /dev/console, /dev/null, /dev/zero   device files (then /init
                    mounts devtmpfs there: the kernel's own list)
  /usr/bin, /tmp, /mnt   empty folders

/init links every applet into /usr/bin (as dunlin's disk has them), sets
the same PATH and HOME as dunlin's init, and starts sh, so both systems
show the same `~ # ` prompt.

    initramfs.py BUSYBOX OUT.cpio.gz
"""
import gzip
import sys

INIT = b"""#!/bin/busybox sh
/bin/busybox --install /usr/bin
mount -t devtmpfs dev /dev
export PATH=/usr/bin:/bin HOME=/ TERM=vt100
cd /
exec sh
"""


def entry(ino, name, mode, data=b"", rdev=(0, 0), nlink=1):
    """One newc header (110 bytes of ASCII hex) + name + data, each
    padded to a multiple of 4 bytes."""
    fields = [ino, mode, 0, 0, nlink, 0, len(data), 0, 0,
              rdev[0], rdev[1], len(name) + 1, 0]
    head = b"070701" + b"".join(b"%08X" % f for f in fields)
    out = head + name.encode() + b"\0"
    out += b"\0" * (-len(out) % 4)
    out += data + b"\0" * (-len(data) % 4)
    return out


def main():
    busybox, out = sys.argv[1], sys.argv[2]
    with open(busybox, "rb") as f:
        bb = f.read()
    DIR, FILE, CHR = 0o040755, 0o100755, 0o020600
    parts = [
        entry(1, "bin", DIR), entry(2, "dev", DIR), entry(3, "usr", DIR),
        entry(4, "usr/bin", DIR), entry(5, "tmp", 0o041777),
        entry(6, "mnt", DIR), entry(7, "proc", DIR),
        entry(10, "bin/busybox", FILE, bb),
        entry(11, "init", FILE, INIT),
        entry(12, "dev/console", CHR, rdev=(5, 1)),
        entry(13, "dev/null", CHR | 0o066, rdev=(1, 3)),
        entry(14, "dev/zero", CHR | 0o066, rdev=(1, 5)),
        entry(0, "TRAILER!!!", 0),
    ]
    with open(out, "wb") as f:
        f.write(gzip.compress(b"".join(parts), mtime=0))


if __name__ == "__main__":
    main()
