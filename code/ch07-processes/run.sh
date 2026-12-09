#!/usr/bin/env bash
# Chapter 7, for verifiers: every run the chapter quotes, in order.
#   1. cargo test for the ELF reader, on this computer (not in QEMU);
#   2. the first 64 bytes of the user program init (xxd);
#   3. DUNLIN_TRACE=exec,proc cargo run: the loader's view of each
#      file, and every fork, exec, exit and wait;
#   4. cargo run: init and its children; exit code 0, no frame lost;
#   5. the self-tests (chapter 2's test.sh): PASS;
#   6. --features fork-cost, debug and release, COST_RUNS boots each
#      (default 5): the time of fork+exit+wait and fork+exec+exit+wait.
# Exit status 0 if every run behaves. Timings vary from run to run.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
source "$here/../lab/env.sh"
cd "$here/../dunlin"
ok=1
log=target/run.log

boot() {  # boot PROFILE FEATURES EXPECTED_EXIT_CODE
    local flags=() dir=debug
    [[ $1 == release ]] && flags+=(--release) && dir=release
    [[ -n $2 ]] && flags+=(--features "$2")
    cargo build --quiet ${flags[@]+"${flags[@]}"} || exit 1
    rm -f "$log.timeout"
    # shellcheck disable=SC2086
    $QEMU $QEMU_FLAGS -kernel "target/riscv64gc-unknown-none-elf/$dir/dunlin" \
        </dev/null >"$log" 2>&1 &
    local qemu=$! code=0
    # The watchdog: dunlin ends QEMU itself; if not, kill it.
    (sleep "$QEMU_TIMEOUT" && kill "$qemu" && touch "$log.timeout") \
        >/dev/null 2>&1 &
    local watchdog=$!
    wait "$qemu" || code=$?
    { kill "$watchdog" && wait "$watchdog"; } 2>/dev/null || true
    local trace=${DUNLIN_TRACE:+DUNLIN_TRACE=$DUNLIN_TRACE }
    echo "== ${trace}cargo run${flags[*]+ ${flags[*]}}"
    # dunlin's lines from the first process on (the memory report
    # before it is chapter 4's, the same in every run).
    tr -d '\r' <"$log" | sed -n '/^dunlin [0-9]/p;/^main: starting/,$p'
    if [[ -e $log.timeout ]]; then
        echo "[stopped by the watchdog after $QEMU_TIMEOUT s]"
        ok=0
    else
        echo "[QEMU exit code $code, expected $3]"
        [[ $code == "$3" ]] || ok=0
    fi
}

echo "== cargo test -p elf --target $(rustc -vV | sed -n 's/^host: //p')"
cargo test --quiet -p elf --target "$(rustc -vV | sed -n 's/^host: //p')" \
    2>&1 | grep -E '^test result|^running' || ok=0
cargo build --quiet || exit 1
echo "== xxd -l 64 target/user/riscv64gc-unknown-none-elf/debug/init"
xxd -l 64 target/user/riscv64gc-unknown-none-elf/debug/init
DUNLIN_TRACE=exec,proc boot debug "" 0
grep -q '^\[trace proc\] pid 1 exit(0): 11 frames freed' "$log" || ok=0
boot debug "" 0
grep -q '^args: argv\[3\] = "init"' "$log" || ok=0
grep -q '^tree: pid 7, parent 6, level 3' "$log" || ok=0
grep -q '^init: child 3 exited, code 42' "$log" || ok=0
# No frame lost: every frame missing at the end is one the heap took.
line=$(tr -d '\r' <"$log" | grep -a '^main: [0-9]* frames free;')
[[ $line =~ ([0-9]+)\ fewer.*by\ ([0-9]+)\ pages ]] &&
    [[ ${BASH_REMATCH[1]} == "${BASH_REMATCH[2]}" ]] || ok=0
echo "== test.sh"
"$here/../ch02-printing/test.sh" || ok=0
for profile in debug release; do
    for _ in $(seq "${COST_RUNS:-5}"); do
        boot "$profile" fork-cost 0
    done
done
if [[ $ok -eq 1 ]]; then echo "ch07: OK"; else echo "ch07: FAILED"; exit 1; fi
