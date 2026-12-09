//! Chapter 11: speaking Linux. The system calls a program built for
//! Linux on riscv64 makes (busybox, with the musl C library), beyond
//! the ones chapters 6 to 9 gave dunlin. Same numbers, same arguments,
//! same answers, as far as dunlin goes; where dunlin has nothing behind
//! a call (signals, users, times of day), the stub says so here.

use crate::fd::File;
use crate::trap::TrapFrame;
use crate::{
    console, keyboard, linux_mem, open, process, sched, space, sysfile, timer,
};
use alloc::vec;

// Errors, with Linux's numbers (include/uapi/asm-generic/errno-base.h).
const EBADF: isize = -9;
const EFAULT: isize = -14;
const ENOTDIR: isize = -20;
const EINVAL: isize = -22;
const EMFILE: isize = -24;
const ENOTTY: isize = -25;
const ERANGE: isize = -34;

fn root() -> usize {
    sched::task(sched::current()).1
}

fn pid() -> isize {
    process::current().unwrap_or(0) as isize
}

/// Copy `bytes` out to the program, then answer `ok`.
fn out(at: usize, bytes: &[u8], ok: isize) -> isize {
    match space::copy_out(root(), at, bytes) {
        Ok(()) => ok,
        Err(()) => EFAULT,
    }
}

/// The calls of this file: its name for the trace and the answer, or
/// None if dunlin has no call `n` at all.
pub fn call(n: usize, frame: &TrapFrame) -> Option<(&'static str, isize)> {
    let r = &frame.regs; // a0..a5 are x10..x15
    let (a0, a1, a2, a3, a4, a5) = (r[10], r[11], r[12], r[13], r[14], r[15]);
    Some(match n {
        17 => ("getcwd", getcwd(a0, a1)),
        23 => ("dup", dup(a0)),
        25 => ("fcntl", fcntl(a0, a1, a2)),
        29 => ("ioctl", ioctl(a0, a1, a2)),
        48 => ("faccessat", faccessat(a0 as isize, a1)),
        49 => ("chdir", chdir(a0)),
        65 => ("readv", vectored(a0, a1, a2, false)),
        66 => ("writev", vectored(a0, a1, a2, true)),
        73 => ("ppoll", ppoll(a0, a1, a2)),
        78 => ("readlinkat", readlinkat(a1)),
        79 => ("newfstatat", newfstatat(a0, a1, a2, a3)),
        96 => ("set_tid_address", pid()), // no threads: the tid is the pid
        101 => ("nanosleep", nanosleep(a0)),
        113 => ("clock_gettime", clock_gettime(a1)),
        115 => ("clock_nanosleep", nanosleep(a2)),
        134 => ("rt_sigaction", rt_sigaction(a2)),
        135 => ("rt_sigprocmask", rt_sigprocmask(a2)),
        144 | 146 => ("setgid", 0), // setgid, setuid: become user 0,
        // which every process already is
        154 => ("setpgid", 0), // no process groups: nothing to change
        155 => ("getpgid", pid()), // ... so each process is its own
        160 => ("uname", uname(a0)),
        166 => ("umask", 0o022), // no permissions: the usual answer
        174..=177 => ("getuid", 0), // getuid, geteuid, getgid, getegid:
        // every process is user 0 (root): dunlin has no users
        178 => ("gettid", pid()),
        214 => ("brk", linux_mem::brk(a0)),
        215 => ("munmap", linux_mem::munmap(a0, a1)),
        222 => ("mmap", linux_mem::mmap(a0, a1, a2, a3, a4, a5)),
        226 => ("mprotect", linux_mem::mprotect()),
        _ => return None,
    })
}

/// getcwd(buf, size): the current directory, with its 0 byte. Linux's
/// system call returns the length, 0 byte included.
fn getcwd(buf: usize, size: usize) -> isize {
    let mut cwd = process::with(|p| p.cwd.clone());
    cwd.push(0);
    if cwd.len() > size {
        return ERANGE;
    }
    out(buf, &cwd, cwd.len() as isize)
}

/// chdir(path): the directory that relative paths start from.
fn chdir(path: usize) -> isize {
    let Ok(text) = space::read_str(root(), path, 256) else {
        return EFAULT;
    };
    let inode = match open::lookup(path) {
        Ok(n) => n,
        Err(e) => return e,
    };
    match crate::files::stat(inode) {
        Ok(i) if i.kind == fs::DIR => {}
        _ => return ENOTDIR,
    }
    let full = process::resolve(&text);
    process::with(|p| p.cwd = full);
    0
}

/// dup(fd): a second number for the same open file, the lowest free.
fn dup(fd: usize) -> isize {
    let Some(file) = process::file(fd) else {
        return EBADF;
    };
    match process::install(file) {
        Some(new) => {
            process::with(|p| p.cloexec &= !(1 << new));
            new as isize
        }
        None => EMFILE,
    }
}

/// fcntl(fd, cmd, arg): the commands busybox uses.
fn fcntl(fd: usize, cmd: usize, arg: usize) -> isize {
    const F_DUPFD: usize = 0; // dup, but to a number >= arg
    const F_GETFD: usize = 1; // the descriptor's flags: close-on-exec
    const F_SETFD: usize = 2;
    const F_GETFL: usize = 3; // the open file's flags
    const F_SETFL: usize = 4;
    const F_DUPFD_CLOEXEC: usize = 1030;
    let Some(file) = process::file(fd) else {
        return EBADF;
    };
    match cmd {
        F_DUPFD | F_DUPFD_CLOEXEC => {
            let new = process::with(|p| {
                let free =
                    (arg..crate::fd::MAX).find(|&n| p.files[n].is_none());
                if let Some(n) = free {
                    p.files[n] = Some(file);
                    p.cloexec &= !(1 << n);
                    if cmd == F_DUPFD_CLOEXEC {
                        p.cloexec |= 1 << n;
                    }
                }
                free
            });
            new.map_or(EMFILE, |n| n as isize)
        }
        F_GETFD => process::with(|p| (p.cloexec >> fd & 1) as isize),
        F_SETFD => {
            process::with(|p| {
                p.cloexec = p.cloexec & !(1 << fd) | ((arg as u32 & 1) << fd)
            });
            0
        }
        // Read-only, write-only or both, by kind; nothing else is kept.
        F_GETFL => match &*file {
            File::PipeRead(_) => 0,
            File::PipeWrite(_) => 1,
            _ => 2,
        },
        F_SETFL => 0, // O_NONBLOCK and friends: not in dunlin, ignored
        _ => EINVAL,
    }
}

/// ioctl(fd, request, arg): a device's own requests. dunlin's only
/// device a program can hold is the console, and it answers as a
/// terminal: its settings (TCGETS, TCSETS) and its size (TIOCGWINSZ).
/// Everything else, and every other file, is "not a terminal".
fn ioctl(fd: usize, request: usize, arg: usize) -> isize {
    const TCGETS: usize = 0x5401;
    const TCSETS: usize = 0x5402; // now
    const TCSETSW: usize = 0x5403; // once output is out (it always is)
    const TCSETSF: usize = 0x5404; // ... and typed keys dropped
    const TIOCGWINSZ: usize = 0x5413;
    let Some(file) = process::file(fd) else {
        return EBADF;
    };
    if !matches!(&*file, File::Console) {
        return ENOTTY;
    }
    match request {
        TCGETS => out(arg, &console::termios(), 0),
        TCSETS | TCSETSW | TCSETSF => {
            let mut t = [0u8; console::TERMIOS_SIZE];
            if space::copy_in(root(), arg, &mut t).is_err() {
                return EFAULT;
            }
            console::set_termios(&t);
            0
        }
        TIOCGWINSZ => {
            // struct winsize: rows, columns (and two unused): 24 x 80,
            // the size every terminal starts with.
            let mut ws = [0u8; 8];
            ws[0..2].copy_from_slice(&24u16.to_le_bytes());
            ws[2..4].copy_from_slice(&80u16.to_le_bytes());
            out(arg, &ws, 0)
        }
        // Job control (TIOCGPGRP, TIOCSPGRP) and the rest: not here.
        _ => ENOTTY,
    }
}

/// faccessat(dirfd, path, mode): may I use this file? There are no
/// permissions in dunlin, so: yes, if it is there.
fn faccessat(dirfd: isize, path: usize) -> isize {
    let _ = dirfd; // AT_FDCWD: openat's rule (a relative path: cwd)
    open::lookup(path).map_or_else(|e| e, |_| 0)
}

/// readlinkat(dirfd, path, buf, size): dunlinfs has no symbolic links,
/// so a file that is there is "not a link" (EINVAL, as Linux says).
fn readlinkat(path: usize) -> isize {
    match open::lookup(path) {
        Ok(_) => EINVAL,
        Err(e) => e,
    }
}

/// newfstatat(dirfd, path, statbuf, flags): fstat by path (stat and
/// lstat in C). AT_EMPTY_PATH with "" means dirfd itself.
fn newfstatat(
    dirfd: usize,
    path: usize,
    statbuf: usize,
    flags: usize,
) -> isize {
    const AT_EMPTY_PATH: usize = 0x1000;
    if flags & AT_EMPTY_PATH != 0
        && space::read_str(root(), path, 1).is_ok_and(|s| s.is_empty())
    {
        return open::fstat(dirfd, statbuf);
    }
    let st = match open::lookup(path).and_then(open::stat_inode) {
        Ok(st) => st,
        Err(e) => return e,
    };
    out(statbuf, &st, 0)
}

/// readv and writev: read or write several pieces at once, given as a
/// list of (address, length) pairs. musl's printf writes this way.
fn vectored(fd: usize, iov: usize, count: usize, write: bool) -> isize {
    let mut done = 0;
    for i in 0..count.min(1024) {
        let (Ok(base), Ok(len)) = (
            space::read_word(root(), iov + 16 * i),
            space::read_word(root(), iov + 16 * i + 8),
        ) else {
            return EFAULT;
        };
        if len == 0 {
            continue;
        }
        let n = if write {
            sysfile::write(fd, base, len)
        } else {
            sysfile::read(fd, base, len)
        };
        if n < 0 {
            return if done > 0 { done } else { n };
        }
        done += n;
        if (n as usize) < len {
            break; // a short read or write: the rest waits
        }
    }
    done
}

/// ppoll(fds, n, timeout, ...): which of these descriptors can be read
/// now? Each entry is Linux's `struct pollfd`: fd (32 bits), events
/// and revents (16 bits each). Only the console ever makes a program
/// wait here; pipes, files and /dev files always say "ready" (a pipe's
/// read may still wait).
fn ppoll(fds: usize, n: usize, timeout: usize) -> isize {
    const POLLIN: u16 = 1;
    const POLLOUT: u16 = 4;
    let deadline = if timeout == 0 {
        None // no timeout: as long as it takes
    } else {
        let (Ok(s), Ok(ns)) = (
            space::read_word(root(), timeout),
            space::read_word(root(), timeout + 8),
        ) else {
            return EFAULT;
        };
        let counts = s as u64 * timer::TIMEBASE + ns as u64 / 100;
        Some(timer::now() + counts)
    };
    let mut table = vec![0u8; 8 * n.min(16)];
    if space::copy_in(root(), fds, &mut table).is_err() {
        return EFAULT;
    }
    loop {
        let mut ready = 0;
        let mut console_only = true;
        for e in table.chunks_mut(8) {
            let fd = i32::from_le_bytes(e[0..4].try_into().unwrap());
            let events = u16::from_le_bytes([e[4], e[5]]);
            let file = (fd >= 0).then(|| process::file(fd as usize)).flatten();
            let revents = match file.as_deref() {
                None => 0,
                Some(File::Console) => {
                    let can_read = console::has_input();
                    (if can_read { POLLIN } else { 0 } | POLLOUT) & events
                }
                Some(_) => {
                    console_only = false;
                    (POLLIN | POLLOUT) & events
                }
            };
            e[6..8].copy_from_slice(&revents.to_le_bytes());
            ready += (revents != 0) as isize;
        }
        let late = deadline.is_some_and(|d| timer::now() >= d);
        if ready > 0 || late || !console_only {
            return out(fds, &table, ready);
        }
        // Nothing yet. Forever: sleep until a key comes. With a
        // timeout: let others run, then look again.
        match deadline {
            None => keyboard::wait_ready(),
            Some(_) => sched::yield_now(),
        }
    }
}

/// nanosleep(request, remaining): wait `request` (seconds, then
/// nanoseconds). dunlin has no timers for programs, so the sleeper
/// looks at the clock each time it gets a turn.
fn nanosleep(request: usize) -> isize {
    let (Ok(s), Ok(ns)) = (
        space::read_word(root(), request),
        space::read_word(root(), request + 8),
    ) else {
        return EFAULT;
    };
    let end = timer::now() + s as u64 * timer::TIMEBASE + ns as u64 / 100;
    while timer::now() < end {
        sched::yield_now();
    }
    0
}

/// clock_gettime(clock, ts): seconds and nanoseconds since the machine
/// started, from the `time` counter. dunlin reads no calendar clock, so
/// every clock (CLOCK_REALTIME too) starts at 0: 1 January 1970.
fn clock_gettime(ts: usize) -> isize {
    let t = timer::now();
    let s = t / timer::TIMEBASE;
    let ns = t % timer::TIMEBASE * 100; // one count is 100 ns
    let mut b = [0u8; 16];
    b[..8].copy_from_slice(&s.to_le_bytes());
    b[8..].copy_from_slice(&ns.to_le_bytes());
    out(ts, &b, 0)
}

/// rt_sigaction(signal, new, old, size): a stub. A signal is the
/// kernel interrupting a program to run one of its functions (Ctrl-C,
/// a child ended). dunlin delivers none: it forgets the handler it is
/// given and says every signal has the default one (all zeros).
fn rt_sigaction(old: usize) -> isize {
    if old != 0 {
        return out(old, &[0u8; 32], 0); // struct sigaction: SIG_DFL
    }
    0
}

/// rt_sigprocmask(how, set, old, size): a stub. Which signals to hold
/// back: none ever come, so the answer "none held" is always true.
fn rt_sigprocmask(old: usize) -> isize {
    if old != 0 {
        return out(old, &[0u8; 8], 0);
    }
    0
}

/// uname(buf): six 65-byte strings: the kernel's name, the machine's
/// name, the release, the version, the hardware, the domain.
fn uname(buf: usize) -> isize {
    let fields: [&str; 6] = [
        "dunlin",
        "dunlin",
        env!("CARGO_PKG_VERSION"),
        "An Operating System from Scratch in Rust",
        "riscv64",
        "(none)",
    ];
    let mut b = vec![0u8; 6 * 65];
    for (i, f) in fields.iter().enumerate() {
        b[65 * i..65 * i + f.len()].copy_from_slice(f.as_bytes());
    }
    out(buf, &b, 0)
}

/// wait4(pid, status, options, rusage): chapter 7's wait, plus what a
/// Linux program may ask for: WNOHANG in `options`, "don't wait if no
/// child has ended yet", and `rusage`, the child's CPU times, which
/// come back all zeros (dunlin does not count them per process).
pub fn wait4(
    pid: usize,
    status: usize,
    options: usize,
    rusage: usize,
) -> isize {
    const WNOHANG: usize = 1;
    let pid = match pid as isize {
        p if p < -1 || p == 0 => -1, // a process group: any child
        p => p,
    };
    let child = process::wait(pid, status, options & WNOHANG != 0);
    if child > 0 && rusage != 0 {
        return out(rusage, &[0u8; 144], child); // struct rusage
    }
    child
}

/// For the trace: how many of a call's arguments mean something.
pub fn arg_count(name: &str) -> usize {
    match name {
        "set_tid_address" | "dup" | "chdir" | "brk" | "uname" | "umask" => 1,
        "getuid" | "gettid" | "setgid" | "getpgid" | "mprotect" => 0,
        "getcwd" | "munmap" | "clock_gettime" | "nanosleep" | "setpgid" => 2,
        "fcntl" | "ioctl" | "readv" | "writev" | "ppoll" | "readlinkat" => 3,
        "faccessat" | "rt_sigaction" | "rt_sigprocmask" => 3,
        "newfstatat" | "clock_nanosleep" | "wait4" => 4,
        _ => 6,
    }
}

/// An unknown call: say so on the console (always, trace or not), and
/// answer ENOSYS, "no such system call". A Linux program is written to
/// live with that answer; many carry on without the call.
pub fn unknown(n: usize, frame: &TrapFrame) -> isize {
    let (name, ..) = sched::task(sched::current());
    let a = &frame.regs[10..13];
    crate::println!(
        "dunlin: pid {} ({name}) made system call {n} ({:#x}, {:#x}, \
         {:#x}): no such call, ENOSYS",
        pid(),
        a[0],
        a[1],
        a[2]
    );
    -38
}
