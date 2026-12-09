#!/usr/bin/env bash
# Chapter 9, for verifiers: every run the chapter quotes, in order. Each
# boot gets a fresh disk from mkfs, and session.sh types the lines into
# dunlin's shell, waiting for each prompt.
#   1. the line editor: a typing mistake fixed with Backspace;
#   2. a session: ls, cat, > and <, pipelines of two and three commands,
#      an error on descriptor 2 while 1 goes into a pipe;
#   3. DUNLIN_TRACE=sys: the system calls behind `echo hi | wc`;
#   4. DUNLIN_TRACE=pipe: producer and consumer taking turns;
#   5. `dsh leak`, the shell that keeps its write ends: `echo hi | wc`
#      hangs, Ctrl-P lists the processes, the script stops QEMU;
#   6. the self-tests (chapter 2's test.sh, with the disk): PASS;
#   7. `producer 16 | consumer`, debug and release, COST_RUNS boots each
#      (default 5): pipe throughput.
# Exit status 0 if every run behaves. Timings vary from run to run.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
source "$here/../lab/env.sh"
cd "$here/../dunlin"
ok=1
log=target/session.log

show() {  # show TITLE: the session's console, from the first prompt on
    echo "== $1"
    tr -d '\r' <"$log" | sed -n '/^main: starting/,$p' |
        grep -v '^qemu-system-riscv64: terminating on signal'
}

session() {  # session TITLE EXPECTED_EXIT_CODE PROFILE FEATURES LINE...
    local title=$1 want=$2 code=0
    shift 2
    "$here/session.sh" "$@" || code=$?
    show "$title"
    echo "[QEMU exit code $code, expected $want]"
    [[ $code == "$want" ]] || ok=0
}

session "the line editor" 0 debug "" \
    'echo hello wrold\x7f\x7f\x7f\x7forld' exit
echo "== the same, with each 0x08 shown as ^H (cat -v)"
tr -d '\r' <"$log" | grep -a '^dunlin\$ echo' | cat -v
grep -q '^hello world$' <(tr -d '\r' <"$log") || ok=0

session "a session" 0 debug "" "ls /bin" "cat /etc/motd" \
    "echo hi > /tmp/x" "cat /tmp/x" "wc < /etc/motd" "ls /bin | grep c" \
    "ls /bin | grep c | wc" "ls /bin | grep | wc" exit
grep -q '^      6      18     119$' <(tr -d '\r' <"$log") || ok=0

DUNLIN_TRACE=sys session "DUNLIN_TRACE=sys: echo hi | wc" 0 debug "" \
    "echo hi | wc" exit
DUNLIN_TRACE=pipe session "DUNLIN_TRACE=pipe: producer 1 | consumer" 0 \
    debug "" "producer 1 | consumer" exit
echo "[trace pipe] lines: $(tr -d '\r' <"$log" | grep -c '^\[trace pipe\]')"
grep -q '^consumer: 1048576 bytes in 256 reads' <(tr -d '\r' <"$log") || ok=0
cargo build --quiet # without the trace again

# The hang: QEMU does not end by itself, so the script stops it (QEMU
# ends on the signal with code 0) after Ctrl-P (0x10) has printed the
# process list.
session "dsh leak: echo hi | wc" 0 debug "" "dsh leak" "echo hi | wc" \
    "@sleep 2" "@raw \x10" "@sleep 1" "@stop"
echo "[stopped by the script after 3 s: no prompt came back]"
grep -q '^pid 5 wc .*blocked .*4=pipe 1 write' <(tr -d '\r' <"$log") ||
    ok=0
session "the same line, without the leak" 0 debug "" "echo hi | wc" exit
grep -q '^      1       1       3$' <(tr -d '\r' <"$log") || ok=0

echo "== test.sh"
"$here/../ch02-printing/test.sh" || ok=0

for profile in debug release; do
    for _ in $(seq "${COST_RUNS:-5}"); do
        "$here/session.sh" "$profile" "" "producer 16 | consumer" exit
        echo "== $profile: producer 16 | consumer"
        tr -d '\r' <"$log" | grep -a '^consumer:'
    done
done
cargo build --quiet
if [[ $ok -eq 1 ]]; then echo "ch09: OK"; else echo "ch09: FAILED"; exit 1; fi
