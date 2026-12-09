#!/usr/bin/env bash
# Chapter 1, for verifiers: build dunlin, boot it in QEMU, print the run and
# check it against expected.txt. A reader never needs this script: the
# chapter types `cargo run` in code/dunlin.
# Usage: code/ch01-power-on/run.sh   (exit status 0 if the run matches)
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
cd "$here/../dunlin"
cargo build --quiet
out=$(mktemp)
# The same machine as the runner in code/dunlin/.cargo/config.toml.
qemu-system-riscv64 -machine virt -nographic -bios default -m 128M -smp 1 \
    -kernel target/riscv64gc-unknown-none-elf/debug/dunlin \
    </dev/null >"$out" 2>&1 &
qemu=$!
# dunlin switches the machine off by itself; if it has not after 30 s,
# stop QEMU so the script never hangs.
(sleep 30 && kill "$qemu") >/dev/null 2>&1 &
watchdog=$!
status=0
wait "$qemu" || status=$?
{ kill "$watchdog" && wait "$watchdog"; } 2>/dev/null || true
cat "$out"
last=$(tail -n 1 "$out" | tr -d '\r')
rm -f "$out"
if [[ $status -eq 0 && $last == "$(cat "$here/expected.txt")" ]]; then
    echo "ch01: OK (last line \"$last\", QEMU exited by itself)"
else
    echo "ch01: FAILED (last line \"$last\", QEMU exit status $status)"
    exit 1
fi
