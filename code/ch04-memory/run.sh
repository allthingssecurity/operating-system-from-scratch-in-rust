#!/usr/bin/env bash
# Chapter 4, for verifiers: every run the chapter quotes, in order.
#   1. cargo run: the RAM from the device tree, the frames, the page
#      tables, one walk, the heap; then chapter 3's five ticks, exit 0;
#   1b. the same with -m 256M: the device tree reports 256 MiB;
#   2. --features demo-write-code: a store to our own code goes through
#      before paging and is a store page fault after it, exit 1;
#   3. the self-tests (chapter 2's test.sh): PASS;
#   4. --features mem-cost, booted COST_RUNS times (default 5): the time
#      counts of 100,000 frame and 100,000 Box allocations and frees;
#      then the same in a release build (PROFILE=release).
# Exit status 0 if every run behaves. Timings vary from run to run.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
source "$here/../lab/env.sh"
cd "$here/../dunlin"
ok=1
log=target/run.log
PROFILE=debug

boot() {  # boot FEATURES EXPECTED_EXIT_CODE
    local kernel=target/riscv64gc-unknown-none-elf/$PROFILE/dunlin
    cargo build --quiet ${1:+--features "$1"} \
        $([[ $PROFILE == release ]] && echo --release) || exit 1
    # shellcheck disable=SC2086
    $QEMU $QEMU_FLAGS -kernel "$kernel" </dev/null >"$log" 2>&1 &
    local qemu=$! code=0
    # The watchdog: dunlin ends QEMU itself; if not, kill it.
    (sleep "$QEMU_TIMEOUT" && kill "$qemu") >/dev/null 2>&1 &
    local watchdog=$!
    wait "$qemu" || code=$?
    { kill "$watchdog" && wait "$watchdog"; } 2>/dev/null || true
    echo "== cargo run${1:+ --features $1} ($PROFILE build, ${QEMU_FLAGS#*-m })"
    tr -d '\r' <"$log" | sed -n '/^dunlin [0-9]/,$p'
    echo "[QEMU exit code $code, expected $2]"
    [[ $code -eq $2 ]] || ok=0
}

boot "" 0
grep -q '^memory: RAM 0x80000000..0x88000000 (128 MiB)' "$log" || ok=0
grep -q '^paging: on, satp = 0x8' "$log" || ok=0
grep -q '^heap: Vec of 1000 squares' "$log" || ok=0
grep -q '^tick 5 ' "$log" || ok=0
QEMU_FLAGS=${QEMU_FLAGS/-m 128M/-m 256M} boot "" 0
grep -q '^memory: RAM 0x80000000..0x90000000 (256 MiB)' "$log" || ok=0
boot demo-write-code 1
grep -q '^demo: the store went through' "$log" || ok=0
grep -q '^exception: store page fault (scause 15)' "$log" || ok=0
echo "== test.sh"
"$here/../ch02-printing/test.sh" || ok=0
for PROFILE in debug release; do
    for _ in $(seq "${COST_RUNS:-5}"); do
        boot mem-cost 0
    done
done
if [[ $ok -eq 1 ]]; then echo "ch04: OK"; else echo "ch04: FAILED"; exit 1; fi
