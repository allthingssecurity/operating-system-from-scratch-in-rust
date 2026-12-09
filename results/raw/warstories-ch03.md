# War stories, chapter 3

## 1. The ticks are always late, by milliseconds
**What happened.** Every tick printed "N us late": 2 to 11 ms in one run, about 10 ms in run.sh's run, about 5 ms in
three more. The next deadline is counted from the previous one, so the lateness does not add up (tick 5 is as late as
tick 1), but it never goes away.
**Evidence.** results/raw/ch03-tick-lateness-mac.txt, ch03-run-mac.txt.
**What it is not.** Not the nice level (nice 0 and 19 give the same), not wfi (a spin loop instead gives the same),
not our handler (it reads `time` a few instructions after the trap). It is how QEMU turns its timer into an
interrupt on this Mac. I did not find the exact cause in QEMU; the chapter reports the numbers and says QEMU's timing
isn't a real board's.

## 2. The bad read did not come to us first
OpenSBI's MEDELEG (0xf0b509) does not hand load access faults or illegal instructions straight to S-mode. They go to
the firmware, which passes them on to our stvec with scause, sepc and stval filled in, so our handler cannot tell the
difference. That is also why chapter 2's `unimp` restarted dunlin: stvec still held 0x8020_0000.
