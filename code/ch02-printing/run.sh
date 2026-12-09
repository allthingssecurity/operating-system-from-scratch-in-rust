#!/usr/bin/env bash
# Chapter 2, for verifiers: every run the chapter quotes, in order.
#   1. the normal boot (cargo run): banner, one formatted line, exit 0;
#   2. the deliberate bug (--features demo-bug): a panic, exit 1;
#   3. the self-tests (test.sh): PASS; and with the bug: FAIL.
# The gdb session is in README.md. Exit status 0 if all four behave.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
source "$here/../lab/env.sh"
cd "$here/../dunlin"
ok=1

boot() {  # boot() FEATURES EXPECTED_EXIT_CODE
    cargo build --quiet ${1:+--features "$1"} || exit 1
    # shellcheck disable=SC2086
    $QEMU $QEMU_FLAGS -kernel target/riscv64gc-unknown-none-elf/debug/dunlin \
        </dev/null >target/run.log 2>&1 &
    local qemu=$! code=0
    (sleep "$QEMU_TIMEOUT" && kill "$qemu") >/dev/null 2>&1 &
    local watchdog=$!
    wait "$qemu" || code=$?
    { kill "$watchdog" && wait "$watchdog"; } 2>/dev/null || true
    echo "== cargo run${1:+ --features $1}"
    tr -d '\r' <target/run.log | sed -n '/^dunlin [0-9]/,$p'
    echo "[QEMU exit code $code, expected $2]"
    [[ $code -eq $2 ]] || ok=0
}

boot "" 0
grep -q '^dunlin 0\.2\.0' target/run.log || ok=0
boot demo-bug 1
echo "== test.sh"
"$here/test.sh" || ok=0
echo "== test.sh demo-bug"
"$here/test.sh" demo-bug && ok=0
if [[ $ok -eq 1 ]]; then echo "ch02: OK"; else echo "ch02: FAILED"; exit 1; fi
