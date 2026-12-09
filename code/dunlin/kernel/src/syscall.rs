//! System calls: a user program's requests to the kernel. The program
//! puts the call's number in a7 and its arguments in a0 to a5, runs
//! `ecall`, and finds the answer in a0. The numbers are the ones Linux
//! uses on RISC-V (its include/uapi/asm-generic/unistd.h).

use crate::trap::TrapFrame;
use crate::{print, println, process, sched, trace, user};

pub const WRITE: usize = 64;
pub const EXIT: usize = 93;
pub const SCHED_YIELD: usize = 124;
pub const GETPID: usize = 172;
// Chapter 7: processes.
pub const GETPPID: usize = 173;
pub const CLONE: usize = 220;
pub const EXECVE: usize = 221;
pub const WAIT4: usize = 260;

/// Errors are negative numbers in a0, with Linux's values.
const BAD_TARGET: isize = -9; // EBADF: nothing to write to there
const BAD_ADDRESS: isize = -14; // EFAULT: not the program's memory
const NO_SUCH_CALL: isize = -38; // ENOSYS: no call with this number

/// Called by the trap handler for an `ecall` from U-mode.
pub fn dispatch(frame: &mut TrapFrame) -> isize {
    let r = &frame.regs; // x10..x17 are a0..a7
    let (n, a0, a1, a2) = (r[17], r[10], r[11], r[12]);
    let id = sched::current();
    let (name, result) = match n {
        WRITE => ("write", write(a0, a1, a2)),
        EXIT => exit(id, a0 as i32),
        SCHED_YIELD => {
            sched::yield_now();
            ("sched_yield", 0)
        }
        GETPID => ("getpid", process::current().unwrap_or(id) as isize),
        GETPPID => ("getppid", process::parent() as isize),
        CLONE => ("clone", process::fork(frame, a0, a1)),
        EXECVE => ("execve", process::exec(frame, a0, a1)),
        WAIT4 => ("wait4", process::wait(a0 as isize, a1)),
        _ => ("unknown", NO_SUCH_CALL),
    };
    if trace::on("sys") {
        match n {
            WRITE => println!(
                "[trace sys] task {id} write({a0}, {a1:#x}, {a2}) = {result}"
            ),
            SCHED_YIELD | GETPID => {
                println!("[trace sys] task {id} {name}() = {result}")
            }
            _ => println!("[trace sys] task {id} call {n} = {result}"),
        }
    }
    result
}

/// write(1, buf, len): put `len` bytes from the program's `buf` on the
/// console. 1 is the only place we can write to.
fn write(to: usize, buf: usize, len: usize) -> isize {
    if to != 1 {
        return BAD_TARGET;
    }
    match user::read(buf, len, print::bytes) {
        Ok(()) => len as isize,
        Err(()) => BAD_ADDRESS,
    }
}

/// exit(code): the program is done. Its task never runs again.
fn exit(id: usize, code: i32) -> ! {
    if trace::on("sys") {
        println!("[trace sys] task {id} exit({code})");
    }
    if process::current().is_some() {
        process::exit(code); // chapter 7: its parent hears of it in wait
    }
    let (name, ..) = sched::task(id);
    println!("user: task {id} ({name}) exited with code {code}");
    sched::exit()
}
