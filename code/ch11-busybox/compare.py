#!/usr/bin/env python3
"""Section 11.8: the same busybox, the same commands, on dunlin and on
Linux, in the same QEMU on the same computer.

    compare.py SYSTEM RUNS        SYSTEM: dunlin or linux

Each run boots the system once (QEMU's command line below), waits for
busybox sh's `~ # ` prompt, types the WORK commands one at a time, and
stops the machine. It prints, per run, the time from starting QEMU to
the first prompt (measured here, on the host) and the time of each
command as the guest measured it (busybox's `time`, or dd's own
"copied, N seconds"); then the median and the spread (min to max).

Before it runs: get.sh (the downloads), session.sh with PREPARE_ONLY=1
(dunlin's release build and disk), initramfs.py (Linux's initramfs).
"""
import os
import re
import statistics
import subprocess
import sys
import threading
import time

HERE = os.path.dirname(os.path.abspath(__file__))
LAB = os.path.join(HERE, "..", "lab")
DUNLIN = os.path.join(HERE, "..", "dunlin")

MACHINE = ["qemu-system-riscv64", "-machine", "virt", "-nographic",
           "-bios", "default", "-m", "128M", "-smp", "1"]
SYSTEMS = {
    "dunlin": MACHINE + [
        "-global", "virtio-mmio.force-legacy=false",
        "-drive", "file=target/disk.img,if=none,format=raw,id=disk",
        "-device", "virtio-blk-device,drive=disk",
        "-kernel", "target/riscv64gc-unknown-none-elf/release/dunlin"],
    "linux": MACHINE + [
        "-kernel", os.path.join(LAB, "cache", "debian", "linux"),
        "-initrd", os.path.join(LAB, "out", "initramfs.cpio.gz"),
        "-append", "console=ttyS0 rdinit=/init quiet"],
}
STOP = {"dunlin": "exit", "linux": "poweroff -f"}

# (name, command). Every command is busybox, the same file on both. The
# time is what busybox's `time` prints (real, 10 ms steps) for the
# loop, and dd's own "copied, N seconds" (the last one printed: in the
# pipe, the reading end's) for the rest.
WORK = [
    ("fork+exec+exit x200",
     "time sh -c 'for i in $(seq 200); do /bin/busybox true; done'"),
    ("pipe 64 MiB",
     "dd if=/dev/zero bs=4096 count=16384 | dd of=/dev/null bs=4096"),
    ("write 4 MiB file", "dd if=/dev/zero of=/tmp/f bs=4096 count=1024"),
    ("read 4 MiB file", "dd if=/tmp/f of=/dev/null bs=4096"),
]
PROMPT = b"~ # "


def run_once(system):
    q = subprocess.Popen(SYSTEMS[system], cwd=DUNLIN, stdin=subprocess.PIPE,
                         stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    start = time.monotonic()
    out = bytearray()
    prompts = []  # time of each prompt, from QEMU's start

    def reader():
        while True:
            chunk = q.stdout.read1(4096)
            if not chunk:
                return
            out.extend(chunk)
            while out.count(PROMPT) > len(prompts):
                prompts.append(time.monotonic() - start)

    threading.Thread(target=reader, daemon=True).start()

    def wait_prompt(n, limit=300):
        end = time.monotonic() + limit
        while len(prompts) < n:
            if time.monotonic() > end or q.poll() is not None:
                raise RuntimeError(f"{system}: no prompt {n}:\n{out[-800:]}")
            time.sleep(0.01)

    wait_prompt(1)
    boot = prompts[0]
    times = []
    for i, (_, cmd) in enumerate(WORK):
        before = len(out)
        q.stdin.write(cmd.encode() + b"\r")
        q.stdin.flush()
        wait_prompt(i + 2)
        text = out[before:].decode(errors="replace")
        m = re.search(r"real\s+(\d+)m\s*([\d.]+)s", text)
        dd = re.findall(r"copied, ([\d.]+) seconds", text)
        if m:
            times.append(int(m.group(1)) * 60 + float(m.group(2)))
        elif dd:
            times.append(float(dd[-1]))
        else:
            raise RuntimeError(f"{system}: no time in:\n{text}")
    q.stdin.write(STOP[system].encode() + b"\r")
    q.stdin.flush()
    try:
        q.wait(30)
    except subprocess.TimeoutExpired:
        q.kill()
    return boot, times, out.decode(errors="replace")


def main():
    system, runs = sys.argv[1], int(sys.argv[2])
    cols = ["boot to prompt"] + [name for name, _ in WORK]
    rows = []
    for r in range(runs):
        boot, times, log = run_once(system)
        rows.append([boot] + times)
        print(f"run {r + 1}: " + ", ".join(
            f"{c} {v:.3f} s" for c, v in zip(cols, rows[-1])), flush=True)
        if r == 0:
            # One whole console log, for the results file.
            with open(os.path.join(DUNLIN, "target",
                                   f"compare-{system}.log"), "w") as f:
                f.write(log.replace("\r", ""))
    print(f"{system}: median (min to max) of {runs} runs, in seconds")
    for i, c in enumerate(cols):
        v = [row[i] for row in rows]
        print(f"  {c:<22} {statistics.median(v):7.3f}"
              f"   ({min(v):.3f} to {max(v):.3f})")


if __name__ == "__main__":
    main()
