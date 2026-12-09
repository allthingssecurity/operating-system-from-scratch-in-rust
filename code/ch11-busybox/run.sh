#!/usr/bin/env bash
# Chapter 11, for verifiers: every run the chapter quotes, in order.
# (Section 11.1's wall is chapter 10's dunlin: tag ch10, with busybox
# copied to /bin; results/raw/ch11-wall-mac.txt.) Each boot gets a
# fresh disk with busybox on it; session.sh types into the shell.
#   1. --features demo-no-auxv, no links (so dsh): busybox dies;
#   2. --features demo-no-linux, no links: every unknown call, and
#      "out of memory";
#   3. DUNLIN_TRACE=sys: busybox sh starting, and ls -l /etc;
#   4. DUNLIN_TRACE=exec,proc: busybox loaded, and what fork and exec cost;
#      then a busybox sh session: uname, links, cd, cat, pipelines, a for
#      loop, dd, sleep and date, ps;
#   5. vi writes a file; wget fetches a page from this computer
#      (python3 -m http.server on 127.0.0.1:8000, the machine's
#      10.0.2.2:8000);
#   6. the self-tests (chapter 2's test.sh): PASS;
#   7. compare.py: dunlin and Linux, the same busybox and commands,
#      COMPARE_RUNS boots each (default 5).
# Port 8000 on this computer must be free. Exit status 0 if every run
# behaves. Timings vary from run to run.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
source "$here/../lab/env.sh"
cd "$here/../dunlin"
ok=1
log=target/session.log
if lsof -nP -iTCP:8000 -sTCP:LISTEN >/dev/null 2>&1; then
    echo "port 8000 is in use on this computer; free it first"
    exit 1
fi
"$here/get.sh" || exit 1

show() {  # show TITLE: the console from the first prompt on, without
    # the terminal's escape sequences (colours, ESC [ 6 n)
    echo "== $1"
    tr -d '\r' <"$log" | sed -n '/^main: starting/,$p' |
        sed $'s/\x1b\\[[0-9;?]*[a-zA-Z]//g' |
        grep -av '^qemu-system-riscv64: terminating on signal'
}

session() {  # session TITLE PROFILE FEATURES LINE...
    local title=$1 code=0
    shift
    "$here/session.sh" "$@" || code=$?
    show "$title"
    echo "[QEMU exit code $code]"
}

NO_LINKS=1 session "demo-no-auxv: chapter 7's stack" debug demo-no-auxv \
    busybox exit
grep -aq 'killed: load page fault' "$log" || ok=0
NO_LINKS=1 session "demo-no-linux: none of linux.rs" debug demo-no-linux \
    busybox "busybox echo hello" exit
grep -aq 'echo: out of memory' "$log" || ok=0

DUNLIN_TRACE=sys session "DUNLIN_TRACE=sys: sh, then ls -l /etc" debug "" \
    "ls -l /etc" exit
grep -aq -- '-rwxr-xr-x    1 0        0               68 Jan  1 00:00 motd' \
    <(show x) || ok=0

DUNLIN_TRACE=exec,proc session "DUNLIN_TRACE=exec,proc: one command" debug "" \
    "/bin/busybox true" exit

session "a busybox sh session" debug "" "uname -a" \
    "ls -l /bin/busybox /usr/bin/ls" "ls /usr/bin | wc -l" "cd /etc" "pwd" \
    "cat motd | grep -c dunlin" "echo hello > /tmp/a; cat /tmp/a; wc -c /tmp/a" \
    "seq 3 | while read i; do echo line \$i; done" \
    "for i in 1 2 3; do /bin/busybox true; done; echo done" \
    "dd if=/dev/zero bs=4096 count=64 | wc -c" "sleep 1; date" "ps" exit
grep -aq '^310$' <(tr -d '\r' <"$log") || ok=0

# vi in raw mode: i, the text, Esc, then :wq and Enter, as keys.
srv=$(mktemp -d)
echo "hello from the Mac" >"$srv/index.html"
python3 -m http.server 8000 --bind 127.0.0.1 --directory "$srv" \
    >/dev/null 2>&1 &
server=$!
sleep 1
SESSION_TIMEOUT=60 session "vi and wget" debug "" "vi /tmp/v" "@sleep 2" \
    "@raw ihello from vi\x1b" "@sleep 1" "@raw :wq\r" "cat /tmp/v" \
    "wget -O - http://10.0.2.2:8000/" exit
kill "$server"
wait "$server" 2>/dev/null
rm -rf "$srv"
grep -aq '^hello from vi$' <(tr -d '\r' <"$log") || ok=0
grep -aq '^hello from the Mac$' <(tr -d '\r' <"$log") || ok=0

echo "== test.sh"
"$here/../ch02-printing/test.sh" | tail -4 || ok=0

PREPARE_ONLY=1 "$here/session.sh" release "" || ok=0
mkdir -p "$here/../lab/out"
python3 -I "$here/initramfs.py" "$here/../lab/cache/busybox/bin/busybox.static" \
    "$here/../lab/out/initramfs.cpio.gz" || ok=0
for system in linux dunlin; do
    echo "== compare.py $system"
    python3 -I "$here/compare.py" "$system" "${COMPARE_RUNS:-5}" || ok=0
done
cargo build --quiet
if [[ $ok -eq 1 ]]; then echo "ch11: OK"; else echo "ch11: FAILED"; exit 1; fi
