#!/usr/bin/env bash
# Chapter 10, for verifiers: every run the chapter quotes, in order.
# Each boot gets a fresh disk; session.sh types into dunlin's shell and
# runs the Mac's side of each exchange.
#   1. --features frame-demo: one ARP request made by hand, its answer;
#   2. --features ping: smoltcp pings the gateway, 10.0.2.2;
#   3. fetch from a web server on this computer (python3 -m http.server
#      on 127.0.0.1:8000, the machine's 10.0.2.2:8000), then httpd,
#      with curl from this computer through port 8080;
#   4. DUNLIN_TRACE=sys: the system calls behind one request;
#   5. the self-tests (chapter 2's test.sh): PASS;
#   6. load.py: 200 requests one after the other, debug and release,
#      COST_RUNS boots each (default 5).
# Ports 8080 and 8000 on this computer must be free. Exit status 0 if
# every run behaves. Timings vary from run to run.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
source "$here/../lab/env.sh"
cd "$here/../dunlin"
ok=1
log=target/session.log host=target/host.log
for port in 8080 8000; do
    if lsof -nP -iTCP:$port -sTCP:LISTEN >/dev/null 2>&1; then
        echo "port $port is in use on this computer; free it first"
        exit 1
    fi
done

show() {  # show TITLE: dunlin's lines from the network card on
    echo "== $1"
    tr -d '\r' <"$log" | sed -n '/^net: virtio-net/,$p' |
        grep -av '^qemu-system-riscv64: terminating on signal'
    if [[ -s $host ]]; then
        echo "-- on this computer:"
        cat "$host"
    fi
}

session() {  # session TITLE PROFILE FEATURES LINE...
    local title=$1 code=0
    shift
    "$here/session.sh" "$@" || code=$?
    show "$title"
    echo "[QEMU exit code $code]"
}

session "cargo run --features frame-demo" debug frame-demo
grep -aq '^net: ARP reply: 10.0.2.2 is at 52:55:0a:00:02:02' \
    <(tr -d '\r' <"$log") || ok=0

session "cargo run --features ping" debug ping exit
[[ $(tr -d '\r' <"$log" | grep -ac 'type 0 from 10.0.2.2, 19 bytes') == 3 ]] ||
    ok=0

# A web server on this computer, for fetch: the machine reaches it as
# 10.0.2.2, QEMU's own address, which QEMU forwards to 127.0.0.1.
mkdir -p target/mac-www
printf 'Hello from the Mac.\n' >target/mac-www/hello.txt
python3 -m http.server 8000 --bind 127.0.0.1 -d target/mac-www \
    >target/mac-server.log 2>&1 &
server=$!
sleep 1
session "fetch, then httpd and curl" debug "" \
    "fetch 10.0.2.2 8000 /hello.txt" "httpd" "@wait ^httpd: listening" \
    "@host curl -s -i http://localhost:8080/" \
    "@host curl -s -i http://localhost:8080/missing.html" "@sleep 1" "@stop"
kill "$server"
wait "$server" 2>/dev/null
grep -aq '^Hello from the Mac.$' <(tr -d '\r' <"$log") || ok=0
grep -aq '^<h1>Hello from dunlin</h1>$' "$host" || ok=0
grep -aq '^httpd: 10.0.2.2 GET /index.html: 200, 237 bytes$' \
    <(tr -d '\r' <"$log") || ok=0

DUNLIN_TRACE=sys session "DUNLIN_TRACE=sys: httpd, one request" debug "" \
    "httpd" "@wait ^httpd: listening" \
    "@host curl -s -o /dev/null -w '%{http_code}\n' http://localhost:8080/" \
    "@sleep 1" "@stop"
grep -aq 'accept(3, ' <(tr -d '\r' <"$log") || ok=0
cargo build --quiet # without the trace again

echo "== test.sh"
"$here/../ch02-printing/test.sh" | tail -3 || ok=0

for profile in debug release; do
    for _ in $(seq "${COST_RUNS:-5}"); do
        SESSION_TIMEOUT=120 "$here/session.sh" "$profile" "" "httpd -q" \
            "@wait ^httpd: listening" \
            "@host python3 ../ch10-network/load.py http://localhost:8080/ 200" \
            "@stop"
        echo "== $profile: httpd -q, load.py 200"
        grep -a '^load:' "$host" || ok=0
    done
done
cargo build --quiet
if [[ $ok -eq 1 ]]; then echo "ch10: OK"; else echo "ch10: FAILED"; exit 1; fi
