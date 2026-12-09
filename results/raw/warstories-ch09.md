# War stories, chapter 9

## A pipe that ate the kernel stack

The first `pipe2` panicked the kernel: `panic at kernel/src/process.rs:298:24: not a process`, from `install`, called
by `pipe2` in a process that had just passed the "is this a process?" check in `syscall::dispatch`. Nothing between
the two calls touched the process table.

What changed it: `Pipe::new()` built the pipe's 4 KiB ring as an array inside the struct (`ring: [u8; 4096]`). With
the ring moved to the heap (`vec![0; SIZE].into_boxed_slice()`, the struct now a few words), the panic went away and
never came back in any run. The likely cause, not proved with the debugger: a debug build copies a value like that
more than once on its way into `Arc::new`, each copy on the task's 16 KiB kernel stack next to the trap frame and the
system call's frames, and the stack overflowed into memory the process lookup depends on.

## A line that lost its Enter

The first scripted session typed `producer 1 | consumer` and the shell showed `producer 1 | con`, then nothing until
the watchdog. The keyboard's queue (chapter 5) held 16 keys and dropped the 17th. QEMU feeds the UART as fast as its
16-byte FIFO empties, and the interrupt handler moves every byte into the queue at once; the shell takes one key per
wake. Two interrupts before the shell's next turn were enough to overflow it, Enter included. Fix: a 256-key queue.

## A bug that stayed after the fix

The hang of section 9.7 was first a cargo feature, `demo-pipe-leak`, which `build.rs` passed on to the user crate.
After a `--features demo-pipe-leak` boot, a plain `cargo run` hung the same way: the leaky `dsh` was still on the
disk. Cargo keeps one build-script run per feature set, and the plain one was already up to date, so `build.rs` did
not run again and `target/files/bin/dsh` (which every build shares) still held the leaky program. Fix: the bug became
a run-time choice, `dsh leak`. The same sharing affects debug and release (one `target/files` for both), so
`session.sh` copies the profile's own user programs into `target/files/bin` before mkfs.
