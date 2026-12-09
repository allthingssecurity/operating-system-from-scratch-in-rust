#!/usr/bin/env bash
# Build dunlin with its self-tests, boot it in QEMU, and turn QEMU's exit
# code into PASS or FAIL. Extra cargo features may follow:
#   code/ch02-printing/test.sh             # the self-tests: PASS
#   code/ch02-printing/test.sh demo-bug    # the same, with the bug: FAIL
# Exit status 0 on PASS, 1 on FAIL. The whole console log is kept in
# code/dunlin/target/test.log.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
source "$here/../lab/env.sh"    # QEMU, QEMU_FLAGS, QEMU_TIMEOUT
cd "$here/../dunlin"
features=selftest${1:+,$1}
cargo build --quiet --features "$features"
log=target/test.log
rm -f "$log.timeout"
# shellcheck disable=SC2086  # QEMU_FLAGS is a list of flags
$QEMU $QEMU_FLAGS -kernel target/riscv64gc-unknown-none-elf/debug/dunlin \
    </dev/null >"$log" 2>&1 &
qemu=$!
# A kernel that never reaches the finisher would hang this script:
# stop QEMU after QEMU_TIMEOUT seconds.
(sleep "$QEMU_TIMEOUT" && kill "$qemu" && touch "$log.timeout") >/dev/null 2>&1 &
watchdog=$!
code=0
wait "$qemu" || code=$?
{ kill "$watchdog" && wait "$watchdog"; } 2>/dev/null || true
# dunlin's lines only: from the banner on, without the firmware's.
tr -d '\r' <"$log" | sed -n '/^dunlin [0-9]/,$p'
[[ -z $(tail -c 1 "$log") ]] || echo   # a line cut off by the timeout
if [[ -e $log.timeout ]]; then
    echo "FAIL: no result after $QEMU_TIMEOUT s; QEMU stopped by the script"
    exit 1
elif [[ $code -eq 0 ]] && grep -q '^selftest: [0-9]* passed, 0 failed' "$log"
then
    echo "PASS: QEMU exit code 0"
else
    echo "FAIL: QEMU exit code $code"
    exit 1
fi
