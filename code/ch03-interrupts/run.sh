#!/usr/bin/env bash
# Chapter 3, for verifiers: every run the chapter quotes, in order.
#   1. cargo run: ticks every second, two keys typed at 2.5 s and 3.5 s
#      come back, QEMU exits 0 after the fifth tick;
#   2. --features demo-bad-access: a load access fault, reported, exit 1;
#   3. --features demo-bad-instruction: an illegal instruction, exit 1;
#   4. the self-tests (chapter 2's test.sh): PASS;
#   5. --features trap-cost, booted COST_RUNS times (default 5): the
#      time counts of a million ebreak traps and of a million empty calls.
# Exit status 0 if every run behaves. Timings vary from run to run.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
source "$here/../lab/env.sh"
cd "$here/../dunlin"
ok=1
log=target/run.log
kernel=target/riscv64gc-unknown-none-elf/debug/dunlin

boot() {  # boot FEATURES EXPECTED_EXIT_CODE [KEYS_SCRIPT]
    cargo build --quiet ${1:+--features "$1"} || exit 1
    # Keys for the guest: a small script's output becomes what QEMU
    # reads from the terminal. No keys: an empty input.
    # shellcheck disable=SC2086
    { if [[ -n ${3:-} ]]; then eval "$3"; fi; } |
        $QEMU $QEMU_FLAGS -kernel "$kernel" >"$log" 2>&1 &
    local qemu=$! code=0
    # The watchdog: dunlin ends QEMU itself; if not, kill it.
    # ($! of a background pipeline is its last command: QEMU.)
    (sleep "$QEMU_TIMEOUT" && kill "$qemu") >/dev/null 2>&1 &
    local watchdog=$!
    wait "$qemu" || code=$?
    { kill "$watchdog" && wait "$watchdog"; } 2>/dev/null || true
    echo "== cargo run${1:+ --features $1}"
    tr -d '\r' <"$log" | sed -n '/^dunlin [0-9]/,$p'
    echo "[QEMU exit code $code, expected $2]"
    [[ $code -eq $2 ]] || ok=0
}

boot "" 0 "sleep 2.5; printf h; sleep 1; printf 'i\r'"
grep -q "^key 0x68 'h'" "$log" || ok=0
grep -q '^tick 5 ' "$log" || ok=0
boot demo-bad-access 1
grep -q '^exception: load access fault (scause 5)' "$log" || ok=0
boot demo-bad-instruction 1
grep -q '^exception: illegal instruction (scause 2)' "$log" || ok=0
echo "== test.sh"
"$here/../ch02-printing/test.sh" || ok=0
for i in $(seq "${COST_RUNS:-5}"); do
    boot trap-cost 0
done
if [[ $ok -eq 1 ]]; then echo "ch03: OK"; else echo "ch03: FAILED"; exit 1; fi
