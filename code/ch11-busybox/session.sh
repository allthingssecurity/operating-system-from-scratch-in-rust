#!/usr/bin/env bash
# Boot dunlin with its disk and its network card, and type into its
# shell the way a person would, as chapter 10's session.sh does.
# Chapter 11: busybox goes on the disk too, as /bin/busybox, with a hard
# link per name in links.txt in /usr/bin (NO_LINKS=1: none), and a
# prompt is dsh's `dunlin$ ` or busybox sh's `/ # ` (PROMPT, a grep -E
# pattern). Two actions, for the Mac's side of the network:
#   @wait REGEX   wait until the console shows a line matching REGEX;
#   @host CMD     run CMD on this computer now (bash -c), its output
#                 going to code/dunlin/target/host.log.
#   session.sh PROFILE FEATURES LINE...
# PROFILE is debug or release. QEMU's user network forwards this
# computer's port HOST_PORT (default 8080) to the machine's port 80.
# The console log goes to code/dunlin/target/session.log.
set -uo pipefail
trap '' PIPE # typing to a QEMU that has ended is not an error here
here=$(cd "$(dirname "$0")" && pwd)
source "$here/../lab/env.sh"
cd "$here/../dunlin"
profile=$1 features=$2
shift 2
flags=() dir=debug
[[ $profile == release ]] && flags+=(--release) && dir=release
[[ -n $features ]] && flags+=(--features "$features")
cargo build --quiet ${flags[@]+"${flags[@]}"} || exit 1
# This build's user programs into the folder mkfs copies (see
# chapter 9's session.sh), then a fresh disk.
bins=target/user/riscv64gc-unknown-none-elf/$dir
for f in "$bins"/*; do
    [[ -f $f && $(head -c 4 "$f" | od -An -c | tr -d ' ') == 177ELF ]] &&
        cp "$f" target/files/bin/
done
# Chapter 11: Alpine's busybox (get.sh downloads it) and its links.
bb=$here/../lab/cache/busybox/bin/busybox.static
[[ -f $bb ]] || "$here/get.sh" >/dev/null || exit 1
rm -rf target/files/usr && mkdir -p target/files/usr/bin
cp "$bb" target/files/bin/busybox
if [[ -f $here/links.txt && -z ${NO_LINKS:-} ]]; then
    while read -r name; do
        ln target/files/bin/busybox "target/files/usr/bin/$name"
    done <"$here/links.txt"
fi
(cd ../dunlin-host && cargo run --quiet -- ../dunlin/target/disk.img \
    ../dunlin/target/files) >target/mkfs.log || exit 1
# PREPARE_ONLY=1: stop here, with the kernel built and the disk made.
[[ -n ${PREPARE_ONLY:-} ]] && exit 0
log=target/session.log fifo=target/session.in hostlog=target/host.log
rm -f "$log" "$fifo" "$log.timeout" "$hostlog"
mkfifo "$fifo"
# shellcheck disable=SC2086
$QEMU $QEMU_FLAGS -global virtio-mmio.force-legacy=false \
    -drive file=target/disk.img,if=none,format=raw,id=disk \
    -device virtio-blk-device,drive=disk \
    -netdev "user,id=net,hostfwd=tcp::${HOST_PORT:-8080}-:80" \
    -device virtio-net-device,netdev=net \
    -kernel "target/riscv64gc-unknown-none-elf/$dir/dunlin" \
    <"$fifo" >"$log" 2>&1 &
qemu=$!
exec 3>"$fifo" # our end of QEMU's input; opening it waits for QEMU
# The watchdog: dunlin ends QEMU itself; if not, kill it.
(sleep "${SESSION_TIMEOUT:-$QEMU_TIMEOUT}" && kill "$qemu" &&
    touch "$log.timeout") >/dev/null 2>&1 &
watchdog=$!
PROMPT=${PROMPT:-'dunlin\$ |[~/][^ ]* # '}
prompts() { tr -d '\r' <"$log" 2>/dev/null | grep -aoE "$PROMPT" | wc -l | tr -d ' '; }
n=0
for line in "$@"; do
    case $line in
    @sleep\ *) sleep "${line#@sleep }" ;;
    @raw\ *) printf '%b' "${line#@raw }" >&3 ;;
    @stop) kill "$qemu" 2>/dev/null ;;
    @wait\ *)
        until tr -d '\r' <"$log" | grep -aqE "${line#@wait }"; do
            kill -0 "$qemu" 2>/dev/null || break
            sleep 0.1
        done
        ;;
    @host\ *)
        echo "\$ ${line#@host }" >>"$hostlog"
        bash -c "${line#@host }" >>"$hostlog" 2>&1
        ;;
    *)
        n=$((n + 1))
        until [[ $(prompts) -ge $n ]]; do
            kill -0 "$qemu" 2>/dev/null || break
            sleep 0.1
        done
        printf '%b\r' "$line" >&3
        ;;
    esac
done
code=0
wait "$qemu" || code=$?
exec 3>&-
{ kill "$watchdog" && wait "$watchdog"; } 2>/dev/null || true
rm -f "$fifo"
[[ -e $log.timeout ]] && echo "[stopped by the watchdog]" >>"$log"
exit "$code"
