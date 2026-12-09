# Settings shared by the lab scripts. Every value can be overridden from the
# environment, so you never need to edit this file:
#   BOX_MEMORY=6 ./linux-box.sh create
# Nothing here is secret. Chapter 1 needs none of this (WRITERS.md): a reader
# installs QEMU and the RISC-V target by hand there.

# The book's root, whichever folder a script is called from.
BOOK=${BOOK:-$(cd "$(dirname "$0")/../.." && pwd)}
RESULTS=${RESULTS:-$BOOK/results}

# --- Pinned versions ---
# Mac values from results/raw/lab-probe-mac.txt (2026-12-08).
# (the Mac's tool versions, written by the lab probe). Fill them in from that
# file, never from memory, and quote the same versions in "Tested on".
RUST=${RUST:-1.100.1}                    # same as code/dunlin/rust-toolchain.toml (stable)
TARGET=${TARGET:-riscv64gc-unknown-none-elf}
QEMU_VERSION=${QEMU_VERSION:-10.1.3}     # qemu-system-riscv64 --version on the Mac (Homebrew; its current stable is 11.1.4)
GDB=${GDB:-riscv64-elf-gdb}              # optional; Apple LLDB (gdb-remote) works too
GDB_VERSION=${GDB_VERSION:-18.1}
LIMA_VERSION=${LIMA_VERSION:-2.2.0}
# The Linux box takes QEMU and gdb from Ubuntu 24.04's apt (qemu-system-misc,
# gdb-multiarch); linux-box.sh create prints the versions it got, and the first
# verifier records them here.
QEMU_VERSION_LINUX=${QEMU_VERSION_LINUX:-8.2.2}  # Ubuntu 24.04 apt (1:8.2.2+ds-0ubuntu1.20), OpenSBI v1.3; 2026-12-08
GDB_VERSION_LINUX=${GDB_VERSION_LINUX:-15.1}    # gdb-multiarch, Ubuntu 15.1-1ubuntu1~24.04.1

# --- Chapter 10: the one library dunlin uses, pinned with = in
# code/dunlin/kernel/Cargo.toml (cargo fetches it from crates.io) ---
SMOLTCP=${SMOLTCP:-0.14.0}               # 0BSD, MSRV 1.91; default-features off

# --- Chapter 11: unmodified static busybox from Alpine Linux (riscv64) ---
ALPINE=${ALPINE:-v3.25}
BUSYBOX_STATIC=${BUSYBOX_STATIC:-1.38.0-r9}   # static-pie, BusyBox v1.38.0
BUSYBOX_APK=${BUSYBOX_APK:-https://dl-cdn.alpinelinux.org/alpine/v$ALPINE/main/riscv64/busybox-static-$BUSYBOX_STATIC.apk}
BUSYBOX_SHA256=${BUSYBOX_SHA256:-d8b07317ed35e1eccdf4264e855d7546adb3f330e4166d6b60e8f6dd183fe508}
CACHE=${CACHE:-$BOOK/code/lab/cache}     # downloads land here (not in git)

# --- QEMU: the one machine dunlin runs on ---
QEMU=${QEMU:-qemu-system-riscv64}
QEMU_FLAGS=${QEMU_FLAGS:--machine virt -nographic -bios default -m 128M -smp 1}
QEMU_TIMEOUT=${QEMU_TIMEOUT:-30}         # seconds: every scripted boot is cut off after this

# --- The Linux box: a small Lima VM standing in for a reader's Linux machine ---
LIMACTL=${LIMACTL:-$(command -v limactl || echo limactl)}
BOX=${BOX:-dunlin-linux}
BOX_CPUS=${BOX_CPUS:-2}
BOX_MEMORY=${BOX_MEMORY:-4}              # GiB
BOX_DISK=${BOX_DISK:-10}                 # GiB
BOX_TEMPLATE=${BOX_TEMPLATE:-template:ubuntu-24.04}
