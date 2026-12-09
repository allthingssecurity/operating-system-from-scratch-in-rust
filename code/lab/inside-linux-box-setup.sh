#!/bin/sh
# Runs inside the Linux box (linux-box.sh create|setup): the tools a reader on
# Ubuntu 24.04 installs, and nothing else. Safe to repeat.
set -e
sudo apt-get update -q
sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -q --no-install-recommends \
  qemu-system-misc gdb-multiarch build-essential curl ca-certificates git python3
if [ ! -x "$HOME/.cargo/bin/rustup" ]; then
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs |
    sh -s -- -y -q --profile minimal --default-toolchain "$RUST"
fi
. "$HOME/.cargo/env"
rustup toolchain install "$RUST" --profile minimal -c rustfmt -c clippy -t "$TARGET"
# The versions the chapters' "Tested on" lists quote for Linux:
. /etc/os-release && echo "os: $PRETTY_NAME ($(uname -m))"
echo "qemu: $(qemu-system-riscv64 --version | head -1)"
echo "gdb: $(gdb-multiarch --version | head -1)"
echo "rust: $(rustc +"$RUST" --version)"
