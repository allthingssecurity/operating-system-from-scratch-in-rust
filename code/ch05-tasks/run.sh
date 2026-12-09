#!/usr/bin/env bash
# Chapter 5, for verifiers: every run the chapter quotes, in order.
#   1. --features demo-one-thing: one long job; keys typed at 1 s and
#      2 s are answered only when it ends;
#   2. --features demo-ab: two tasks take turns, A 1 B 1 A 2 ...;
#   3. --features demo-hog: a task that never yields freezes the
#      others; the watchdog stops QEMU after HANG_TIMEOUT seconds;
#   4. --features demo-hog,preempt: the same, with preemption: A and B
#      finish;
#   5. --features fairness: three busy tasks for two seconds, a table;
#   6. --features demo-race: lost updates without a lock, none with;
#   7. --features demo-deadlock: hangs, stopped by the watchdog;
#   8. --features demo-deadlock,lock-order: finishes;
#   9. cargo run: the long job and the keys as two tasks;
#  10. the self-tests (chapter 2's test.sh): PASS;
#  11. --features switch-cost, booted COST_RUNS times (default 5).
# Exit status 0 if every run behaves. Timings vary from run to run.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
source "$here/../lab/env.sh"
cd "$here/../dunlin"
ok=1
log=target/run.log
kernel=target/riscv64gc-unknown-none-elf/debug/dunlin
HANG_TIMEOUT=${HANG_TIMEOUT:-5}
keys="sleep 1; printf h; sleep 1; printf i"

boot() {  # boot FEATURES EXPECTED_EXIT_CODE|hang [KEYS_SCRIPT]
    cargo build --quiet ${1:+--features "$1"} || exit 1
    local limit=$QEMU_TIMEOUT
    [[ $2 == hang ]] && limit=$HANG_TIMEOUT
    rm -f "$log.timeout"
    # shellcheck disable=SC2086
    { if [[ -n ${3:-} ]]; then eval "$3"; fi; } |
        $QEMU $QEMU_FLAGS -kernel "$kernel" >"$log" 2>&1 &
    local qemu=$! code=0
    # The watchdog: dunlin ends QEMU itself; if not, kill it.
    (sleep "$limit" && kill "$qemu" && touch "$log.timeout") \
        >/dev/null 2>&1 &
    local watchdog=$!
    wait "$qemu" || code=$?
    { kill "$watchdog" && wait "$watchdog"; } 2>/dev/null || true
    echo "== cargo run${1:+ --features $1}"
    # dunlin's lines from the first task line on (chapter 4's memory
    # report before it is the same in every run).
    tr -d '\r' <"$log" | sed -n '/^dunlin [0-9]/p;/^  page 0x2000002000/,$p' |
        grep -v '^  page ' | grep -v '^qemu-system'
    if [[ -e $log.timeout ]]; then
        echo "[stopped by the watchdog after $limit s, expected $2]"
        [[ $2 == hang ]] || ok=0
    else
        echo "[QEMU exit code $code, expected $2]"
        [[ $code == "$2" ]] || ok=0
    fi
}

boot demo-one-thing 0 "$keys"
grep -q "^key 0x68 'h' typed at" "$log" || ok=0
boot demo-ab 0
[[ $(tr -d '\r' <"$log" | grep -aE '^[AB] [0-9]$' | tr '\n' ' ') == \
    "A 1 B 1 A 2 B 2 A 3 B 3 " ]] || ok=0
boot demo-hog hang
grep -q '^hog: working, never yielding' "$log" || ok=0
boot demo-hog,preempt 0
grep -q '^main: A and B are done' "$log" || ok=0
boot fairness 0
boot demo-race 0
grep -q '^race: spin lock: 2000000 adds, counter = 2000000, lost 0' "$log" ||
    ok=0
boot demo-deadlock hang
grep -q '^right: has Y, wants X' "$log" || ok=0
boot demo-deadlock,lock-order 0
grep -q '^main: left and right are done' "$log" || ok=0
boot "" 0 "$keys"
grep -q '^primes: 25997 primes' "$log" || ok=0
grep -q "^key 0x69 'i' typed at" "$log" || ok=0
echo "== test.sh"
"$here/../ch02-printing/test.sh" || ok=0
for _ in $(seq "${COST_RUNS:-5}"); do
    boot switch-cost 0
done
if [[ $ok -eq 1 ]]; then echo "ch05: OK"; else echo "ch05: FAILED"; exit 1; fi
