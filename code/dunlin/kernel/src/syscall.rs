//! System calls: a user program's requests to the kernel. The program
//! puts the call's number in a7 and its arguments in a0 to a5, runs
//! `ecall`, and finds the answer in a0. The numbers are the ones Linux
//! uses on RISC-V (its include/uapi/asm-generic/unistd.h).

use crate::open::{self, FSTAT, GETDENTS64, LSEEK, OPENAT};
use crate::sysnet::{
    ACCEPT, ACCEPT4, BIND, CONNECT, LISTEN, RECVFROM, SENDTO, SETSOCKOPT,
    SHUTDOWN, SOCKET,
};
use crate::trap::TrapFrame;
use crate::{
    linux, print, println, process, sched, sysfile, sysnet, trace, user,
};

// Chapter 9: file descriptors and pipes.
pub const DUP3: usize = 24;
pub const CLOSE: usize = 57;
pub const PIPE2: usize = 59;
pub const READ: usize = 63;
pub const WRITE: usize = 64;
pub const EXIT: usize = 93;
pub const EXIT_GROUP: usize = 94; // chapter 11: all threads (we have one)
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
    let r = frame.regs; // x10..x17 are a0..a7 (chapter 11: a copy)
    let (n, a0, a1, a2, a3) = (r[17], r[10], r[11], r[12], r[13]);
    let id = sched::current();
    let proc = process::current();
    let (name, result) = match n {
        // Chapter 9: a process reads and writes through its descriptor
        // table; a chapter 6 task (no process) has only the console.
        WRITE if proc.is_some() => ("write", sysfile::write(a0, a1, a2)),
        WRITE => ("write", write(a0, a1, a2)),
        READ if proc.is_some() => ("read", sysfile::read(a0, a1, a2)),
        CLOSE if proc.is_some() => ("close", sysfile::close(a0)),
        DUP3 if proc.is_some() => ("dup3", sysfile::dup3(a0, a1, a2)),
        PIPE2 if proc.is_some() => ("pipe2", sysfile::pipe2(a0, a1)),
        // Chapter 8: files.
        OPENAT => ("openat", open::openat(a0 as isize, a1, a2)),
        GETDENTS64 => ("getdents64", open::getdents64(a0, a1, a2)),
        LSEEK => ("lseek", open::lseek(a0, a1 as isize, a2)),
        FSTAT => ("fstat", open::fstat(a0, a1)),
        EXIT | EXIT_GROUP => exit(id, a0 as i32),
        SCHED_YIELD => {
            sched::yield_now();
            ("sched_yield", 0)
        }
        GETPID => ("getpid", process::current().unwrap_or(id) as isize),
        GETPPID => ("getppid", process::parent() as isize),
        CLONE => ("clone", process::fork(frame, a0, a1)),
        // Chapter 11: execve passes the environment on; wait4 the
        // child's CPU times; the rest of Linux's calls are in linux.rs.
        EXECVE => ("execve", process::exec(frame, a0, a1, a2)),
        WAIT4 => ("wait4", linux::wait4(a0, a1, a2, a3)),
        // Chapter 10: sockets.
        SOCKET if proc.is_some() => ("socket", sysnet::socket(a0, a1)),
        BIND if proc.is_some() => ("bind", sysnet::bind(a0, a1, a2)),
        LISTEN if proc.is_some() => ("listen", sysnet::listen(a0, a1)),
        ACCEPT | ACCEPT4 if proc.is_some() => {
            ("accept", sysnet::accept(a0, a1, a2))
        }
        CONNECT if proc.is_some() => ("connect", sysnet::connect(a0, a1, a2)),
        SENDTO if proc.is_some() => {
            ("sendto", sysnet::sendto(a0, a1, a2, r[14]))
        }
        RECVFROM if proc.is_some() => {
            ("recvfrom", sysnet::recvfrom(a0, a1, a2))
        }
        SETSOCKOPT if proc.is_some() => {
            ("setsockopt", sysnet::setsockopt(a0, a1, a2))
        }
        SHUTDOWN if proc.is_some() => ("shutdown", sysnet::shutdown(a0, a1)),
        _ if proc.is_none() => ("unknown", NO_SUCH_CALL),
        // (The demo-no-linux feature: dunlin as chapter 9 left it.)
        _ if cfg!(feature = "demo-no-linux") => {
            ("unknown", linux::unknown(n, frame))
        }
        _ => match linux::call(n, frame) {
            Some(answer) => answer,
            None => ("unknown", linux::unknown(n, frame)),
        },
    };
    if trace::on("sys") {
        // Chapter 9: a process by its PID, as strace would.
        let who = match proc {
            Some(pid) => alloc::format!("pid {pid}"),
            None => alloc::format!("task {id}"),
        };
        match n {
            WRITE => println!(
                "[trace sys] {who} write({a0}, {a1:#x}, {a2}) = {result}"
            ),
            SCHED_YIELD | GETPID => {
                println!("[trace sys] {who} {name}() = {result}")
            }
            DUP3 => {
                println!("[trace sys] {who} dup3({a0}, {a1}, {a2}) = {result}")
            }
            PIPE2 => {
                println!("[trace sys] {who} pipe2({a0:#x}, {a1}) = {result}")
            }
            CLONE => {
                println!("[trace sys] {who} clone({a0}, {a1:#x}) = {result}")
            }
            EXECVE => println!("[trace sys] {who} execve({a0:#x}) = {result}"),
            // Chapter 11: with its options (1: WNOHANG).
            WAIT4 => println!(
                "[trace sys] {who} wait4({}, {a1:#x}, {a2}) = {result}",
                a0 as isize
            ),
            OPENAT => {
                let (_, root, ..) = sched::task(id);
                let path = crate::space::read_str(root, a1, 256);
                let path = path.unwrap_or_default();
                let path = core::str::from_utf8(&path).unwrap_or("?");
                println!(
                    "[trace sys] {who} openat({}, \"{path}\", {a2:#o}) \
                     = {result}",
                    a0 as isize
                )
            }
            CLOSE => println!("[trace sys] {who} close({a0}) = {result}"),
            READ | GETDENTS64 | LSEEK | FSTAT => println!(
                "[trace sys] {who} {name}({a0}, {a1:#x}, {a2}) = {result}"
            ),
            SOCKET | LISTEN | SETSOCKOPT | SHUTDOWN => println!(
                "[trace sys] {who} {name}({a0}, {a1}, {a2}) = {result}"
            ),
            ACCEPT | ACCEPT4 => println!(
                "[trace sys] {who} accept({a0}, {a1:#x}, {a2:#x}) = {result}"
            ),
            BIND | CONNECT | SENDTO | RECVFROM => println!(
                "[trace sys] {who} {name}({a0}, {a1:#x}, {a2}) = {result}"
            ),
            _ if name == "unknown" => {
                println!("[trace sys] {who} call {n} = {result}")
            }
            // Chapter 11: Linux's calls, with as many arguments as each
            // one has, in hexadecimal.
            _ => {
                let args = [a0, a1, a2, a3, r[14], r[15]];
                let shown = &args[..linux::arg_count(name)];
                print!("[trace sys] {who} {name}(");
                for (i, a) in shown.iter().enumerate() {
                    let comma = if i > 0 { ", " } else { "" };
                    print!("{comma}{a:#x}");
                }
                // An address comes back in hexadecimal too.
                if matches!(name, "brk" | "mmap") && result > 0 {
                    println!(") = {result:#x}");
                } else {
                    println!(") = {result}");
                }
            }
        }
    }
    result
}

/// write(1, buf, len) from a chapter 6 task, which is not a process
/// and has no descriptors: put the bytes on the console.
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
    if let Some(pid) = process::current() {
        if trace::on("sys") {
            println!("[trace sys] pid {pid} exit({code})");
        }
        process::exit(code); // chapter 7: its parent hears of it in wait
    }
    if trace::on("sys") {
        println!("[trace sys] task {id} exit({code})");
    }
    let (name, ..) = sched::task(id);
    println!("user: task {id} ({name}) exited with code {code}");
    sched::exit()
}
