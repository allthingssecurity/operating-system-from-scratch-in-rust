# War stories, chapter 5

## An instruction page fault in our own code, the first time a tick switched tasks

Mac, QEMU 10.1.3, 2026-12-08. The first version of preemption (`sched::on_tick` calling `yield_now` from inside the
timer's trap handler) worked for `demo-ab` (no preemption) and crashed `demo-hog,preempt` and `fairness` at once:

```
hog: working, never yielding
exception: instruction page fault (scause 12)
  sepc  = 0x80204ea6  the instruction
  stval = 0x80204ea6  the address or the bits it used
panic at kernel/src/trap.rs:99:9
  unhandled exception
```

`0x80204ea6` is inside our own code, which chapter 4 maps readable and runnable. The page was fine; the CPU's mode
was not. `sret` returns to the mode in `sstatus.SPP` (privileged spec: SPP=1 supervisor, 0 the least-privileged
mode), and every `sret` sets SPP to 0 afterwards. The sequence that broke it: task A is preempted (trap: SPP=1), the
switch goes to task B, which was preempted earlier and now returns from *its* trap with `sret` (SPP becomes 0). B
later gives up the CPU with `yield_now`, which is a plain function call, no trap. A resumes inside its old trap
handler and runs `sret` with SPP=0: the CPU drops to the least-privileged mode, where none of chapter 4's kernel
pages may be run, so the very next instruction fetch faults.

Fix: `sched::on_tick` reads `sstatus` before it switches away and writes it back when the task runs again (xv6's
`kerneltrap` does the same with `sstatus` and `sepc`; our `sepc` is already in the trap frame). After the fix,
`demo-hog,preempt`, `fairness` and every other run in `run.sh` pass.
