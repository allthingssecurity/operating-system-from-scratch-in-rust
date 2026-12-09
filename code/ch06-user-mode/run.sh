#!/usr/bin/env bash
# Chapter 6, for verifiers: every run the chapter quotes, in order.
#   1. --features demo-kernel-bug: a kernel task's wild store is a
#      store page fault in the kernel, and the panic ends everything;
#   2. --features demo-irq-off: a kernel task turns interrupts off and
#      loops; nothing else runs; the watchdog stops QEMU after
#      HANG_TIMEOUT seconds;
#   3. DUNLIN_TRACE=sys cargo run: two copies of a user program, every
#      system call traced;
#   4. DUNLIN_TRACE=sys --features demo-bad-pointer: four bad writes,
#      each refused with an error;
#   5. --features demo-protect: three programs break the rules (two
#      are killed, one loops and is preempted); a fourth finishes;
#   6. the self-tests (chapter 2's test.sh): PASS;
#   7. --features syscall-cost, booted COST_RUNS times (default 5).
# Exit status 0 if every run behaves. Timings vary from run to run.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
source "$here/../lab/env.sh"
cd "$here/../dunlin"
ok=1
log=target/run.log
kernel=target/riscv64gc-unknown-none-elf/debug/dunlin
HANG_TIMEOUT=${HANG_TIMEOUT:-5}

boot() {  # boot FEATURES EXPECTED_EXIT_CODE|hang [TRACE]
    # The trace switch is read at build time; unset means off.
    env ${3:+DUNLIN_TRACE=$3} cargo build --quiet ${1:+--features "$1"} ||
        exit 1
    local limit=$QEMU_TIMEOUT
    [[ $2 == hang ]] && limit=$HANG_TIMEOUT
    rm -f "$log.timeout"
    # shellcheck disable=SC2086
    $QEMU $QEMU_FLAGS -kernel "$kernel" </dev/null >"$log" 2>&1 &
    local qemu=$! code=0
    # The watchdog: dunlin ends QEMU itself; if not, kill it.
    (sleep "$limit" && kill "$qemu" && touch "$log.timeout") \
        >/dev/null 2>&1 &
    local watchdog=$!
    wait "$qemu" || code=$?
    { kill "$watchdog" && wait "$watchdog"; } 2>/dev/null || true
    echo "== ${3:+DUNLIN_TRACE=$3 }cargo run${1:+ --features $1}"
    # dunlin's lines after chapter 4's memory report, which is the
    # same in every run (test.sh shows it whole).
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

boot demo-kernel-bug 1
grep -q '^exception: store page fault (scause 15)' "$log" || ok=0
grep -q '^A 2' "$log" && ok=0
boot demo-irq-off hang
grep -q '^frozen: interrupts off' "$log" || ok=0
boot "" 0 sys
[[ $(grep -c '^hello from user mode' "$log") == 2 ]] || ok=0
grep -q '^\[trace sys\] task 2 getpid() = 2' "$log" || ok=0
boot demo-bad-pointer 0 sys
[[ $(grep -c '^\[trace sys\] task 1 write(1, .*) = -14' "$log") == 3 ]] ||
    ok=0
grep -q '^badptr: all four writes refused' "$log" || ok=0
boot demo-protect 0
grep -q '^user: task 1 (wild) killed: store page fault' "$log" || ok=0
grep -q '^user: task 2 (csr) killed: illegal instruction' "$log" || ok=0
[[ $(grep -c '^steady: still running' "$log") == 3 ]] || ok=0
grep -q '^main: steady is done' "$log" || ok=0
echo "== test.sh"
"$here/../ch02-printing/test.sh" || ok=0
for _ in $(seq "${COST_RUNS:-5}"); do
    boot syscall-cost 0
done
if [[ $ok -eq 1 ]]; then echo "ch06: OK"; else echo "ch06: FAILED"; exit 1; fi
