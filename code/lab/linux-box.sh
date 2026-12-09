#!/bin/sh
# The Linux box: a small Lima VM on the Mac (Ubuntu 24.04 arm64, 2 CPUs,
# 4 GiB, 10 GiB disk) with QEMU and gdb-multiarch from apt and Rust through
# rustup. It stands in for a reader's Linux machine: every chapter is
# verified on it as well as on the Mac (VERIFY.md).
#
#   create   make the VM, start it, install QEMU, gdb and Rust, print versions
#   setup    run the install again (it is safe to repeat)
#   run DIR CMD...
#            copy DIR (a chapter's worktree) to the VM's own disk and run CMD
#            there, e.g. ./linux-box.sh run /path/to/wt-ch04 code/ch04-memory/run.sh
#   shell    log in;  start | stop | delete | status
#   --dry-run (first argument) prints the commands instead of running them.
#
# limactl runs niced and the VM has 2 CPUs, so the Mac stays responsive.
# Stop the box when you are done. It never touches any other Lima instance.
# Usage: ./linux-box.sh [--dry-run] create|setup|run DIR CMD...|shell|start|stop|delete|status
LAB=$(cd "$(dirname "$0")" && pwd)
. "$LAB/env.sh"
DRY=
[ "$1" = "--dry-run" ] && { DRY=1; shift; }
CMD=$1
[ -n "$CMD" ] && shift
usage() { sed -n 's/^# Usage: //p' "$0"; exit 1; }
run() {
  if [ -n "$DRY" ]; then echo "would run: $*"; else "$@"; fi
}
L() { run nice -n 10 "$LIMACTL" "$@"; }
in_box() {
  L shell --workdir / "$BOX" env RUST="$RUST" TARGET="$TARGET" \
    QEMU_FLAGS="$QEMU_FLAGS" QEMU_TIMEOUT="$QEMU_TIMEOUT" sh -c "$1"
}
case $CMD in
  create)
    if "$LIMACTL" list -q 2>/dev/null | grep -qx "$BOX"; then
      echo "$BOX exists already: linux-box.sh start, or setup to reinstall"
    else
      # Only the lab folder is mounted (read-only, for the setup script);
      # chapter code is copied in with `run`, so the VM builds on its own disk.
      # No containerd: the template installs it by default, the book never
      # uses it, and it slows the first start.
      L create --name="$BOX" --cpus="$BOX_CPUS" --memory="$BOX_MEMORY" \
        --disk="$BOX_DISK" --mount-only "$LAB" --containerd=none \
        --tty=false "$BOX_TEMPLATE" || exit 1
    fi
    L start "$BOX" || exit 1
    in_box "sh '$LAB/inside-linux-box-setup.sh'"
    ;;
  setup)
    in_box "sh '$LAB/inside-linux-box-setup.sh'"
    ;;
  run)
    DIR=$1
    [ -n "$DIR" ] && [ -d "$DIR" ] && [ $# -ge 2 ] || usage
    shift
    NAME=$(basename "$DIR")
    in_box "rm -rf \"\$HOME/work/$NAME\" && mkdir -p \"\$HOME/work\"" || exit 1
    L copy -r "$DIR" "$BOX:work/$NAME" || exit 1
    in_box "cd \"\$HOME/work/$NAME\" && . \"\$HOME/.cargo/env\" && $*"
    ;;
  shell) L shell "$BOX" ;;
  start) L start "$BOX" ;;
  stop) L stop "$BOX" ;;
  delete) L delete -f "$BOX" ;;
  status) L list ;;
  *) usage ;;
esac
