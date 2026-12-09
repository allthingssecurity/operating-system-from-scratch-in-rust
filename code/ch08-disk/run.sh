#!/usr/bin/env bash
# Chapter 8, for verifiers: every run the chapter quotes, in order.
#   1. cargo test for the filesystem's layout, on this computer;
#   2. a raw 1 MiB disk image made with dd, then --features disk-demo
#      booted twice: sector 0 as the Mac wrote it, sector 1 written by
#      the first boot and found again by the second;
#   3. mkfs (code/dunlin-host) on target/files: the disk image;
#   4. cargo run, twice: init lists /, lists /bin, cats a file, adds a
#      line to /notes.txt and cats it; the second boot finds the
#      first boot's line;
#   5. DUNLIN_TRACE=fs,sys: one more boot, every path lookup traced;
#   6. the self-tests (chapter 2's test.sh): PASS;
#   7. --features disk-cost on a 16 MiB scratch image, COST_RUNS boots
#      (default 5), then the same with QEMU's cache=unsafe.
# Exit status 0 if every run behaves. Timings vary from run to run.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
source "$here/../lab/env.sh"
cd "$here/../dunlin"
ok=1
log=target/run.log
kernel=target/riscv64gc-unknown-none-elf/debug/dunlin

boot() {  # boot FEATURES IMAGE [CACHE]
    cargo build --quiet ${1:+--features "$1"} || exit 1
    rm -f "$log.timeout"
    # shellcheck disable=SC2086
    $QEMU $QEMU_FLAGS -global virtio-mmio.force-legacy=false \
        -drive "file=$2,if=none,format=raw,id=disk${3:+,cache=$3}" \
        -device virtio-blk-device,drive=disk \
        -kernel "$kernel" </dev/null >"$log" 2>&1 &
    local qemu=$! code=0
    # The watchdog: dunlin ends QEMU itself; if not, kill it.
    (sleep "$QEMU_TIMEOUT" && kill "$qemu" && touch "$log.timeout") \
        >/dev/null 2>&1 &
    local watchdog=$!
    wait "$qemu" || code=$?
    { kill "$watchdog" && wait "$watchdog"; } 2>/dev/null || true
    local trace=${DUNLIN_TRACE:+DUNLIN_TRACE=$DUNLIN_TRACE }
    echo "== ${trace}cargo run${1:+ --features $1} (disk $2${3:+, cache=$3})"
    # dunlin's lines from the disk on (the lines before it are the
    # earlier chapters', the same in every run).
    tr -d '\r' <"$log" | sed -n '/^dunlin [0-9]/p;/^virtio:/,$p'
    if [[ -e $log.timeout ]]; then
        echo "[stopped by the watchdog after $QEMU_TIMEOUT s]"
        ok=0
    else
        echo "[QEMU exit code $code, expected 0]"
        [[ $code == 0 ]] || ok=0
    fi
}

host=$(rustc -vV | sed -n 's/^host: //p')
echo "== cargo test -p fs --target $host"
cargo test --quiet -p fs --target "$host" 2>&1 |
    grep -E '^test result|^running' || ok=0

echo "== printf 'hello from the Mac' | dd of=target/disk.img bs=1048576 conv=sync"
printf 'hello from the Mac' |
    dd of=target/disk.img bs=1048576 conv=sync 2>/dev/null
boot disk-demo target/disk.img
grep -q 'read it back: "dunlin was here: boot 1"' "$log" || ok=0
boot disk-demo target/disk.img
grep -q '^disk: sector 1: "dunlin was here: boot 1"' "$log" || ok=0

cargo build --quiet || exit 1   # target/files, for mkfs
echo "== mkfs target/disk.img target/files"
(cd ../dunlin-host && cargo run --quiet -- ../dunlin/target/disk.img \
    ../dunlin/target/files) || ok=0
boot "" target/disk.img
grep -q '^note 1' "$log" || ok=0
boot "" target/disk.img
grep -q '^note 2' "$log" || ok=0
grep -q '^note: /notes.txt had 1 lines' "$log" || ok=0
DUNLIN_TRACE=fs,sys boot "" target/disk.img
grep -q '^\[trace fs\]   "ls" in inode 2: inode 7' "$log" || ok=0
cargo build --quiet   # without the trace again

echo "== test.sh"
"$here/../ch02-printing/test.sh" || ok=0

dd if=/dev/zero of=target/cost.img bs=1048576 count=16 2>/dev/null
for cache in "" unsafe; do
    for _ in $(seq "${COST_RUNS:-5}"); do
        boot disk-cost target/cost.img "$cache"
    done
done
cargo build --quiet
if [[ $ok -eq 1 ]]; then echo "ch08: OK"; else echo "ch08: FAILED"; exit 1; fi
