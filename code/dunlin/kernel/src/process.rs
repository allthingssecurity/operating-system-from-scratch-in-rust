//! Processes. A process is a running program: an address space, one
//! task, and a record with its id, its parent's id and, once it has
//! ended, its exit code. fork makes one, exec changes its program,
//! exit ends it, and wait clears it away.

use crate::exec;
use crate::fd::{self, File};
use crate::lock::SpinLock;
use crate::trap::{self, SPP, TrapFrame};
use crate::{csr, files, paging, println, sched, space, trace};
use alloc::{string::String, sync::Arc, vec::Vec};

/// One process's record.
struct Process {
    pid: usize,
    parent: usize, // 0 for the first: the kernel started it
    task: usize,   // its task in the scheduler
    exit_code: Option<i32>, // Some once it has ended
    files: fd::Table, // chapter 9: its descriptors, 0 to 15
}

struct Table {
    list: Vec<Process>,
    next_pid: usize,
}

static TABLE: SpinLock<Table> = SpinLock::new(Table {
    list: Vec::new(),
    next_pid: 1,
});

impl Table {
    fn add(&mut self, parent: usize, task: usize) -> usize {
        let pid = self.next_pid;
        self.next_pid += 1;
        self.list.push(Process {
            pid,
            parent,
            task,
            exit_code: None,
            files: Default::default(),
        });
        pid
    }

    fn get(&mut self, pid: usize) -> Option<&mut Process> {
        self.list.iter_mut().find(|p| p.pid == pid)
    }
}

// Errors, with Linux's numbers.
const ENOENT: isize = -2; // no program with that name
const EIO: isize = -5; // the disk failed us
const EACCES: isize = -13; // a directory, not a program
const E2BIG: isize = -7; // too many arguments
const ENOEXEC: isize = -8; // not a program we can load
const ECHILD: isize = -10; // no child to wait for
const EFAULT: isize = -14; // a pointer that is not the program's
const EINVAL: isize = -22; // a kind of clone we do not do

/// sstatus bit 5, SPIE: interrupts on once `sret` is in U-mode.
const SPIE: usize = 1 << 5;

/// The id of the process running now, if the running task is one.
pub fn current() -> Option<usize> {
    let task = sched::current();
    let t = TABLE.lock_irq();
    let p = t
        .list
        .iter()
        .find(|p| p.task == task && p.exit_code.is_none());
    p.map(|p| p.pid)
}

/// The parent's id of the process running now.
pub fn parent() -> usize {
    let me = current().expect("not a process");
    TABLE.lock_irq().get(me).map_or(0, |p| p.parent)
}

/// A program's name for the scheduler, which keeps `&'static str`s:
/// the last part of its path, kept once per distinct name.
fn intern(path: &[u8]) -> &'static str {
    static NAMES: SpinLock<Vec<&'static str>> = SpinLock::new(Vec::new());
    let last = path.rsplit(|&c| c == b'/').next().unwrap_or(path);
    let last = core::str::from_utf8(last).unwrap_or("?");
    let mut names = NAMES.lock_irq();
    if let Some(n) = names.iter().find(|n| **n == last) {
        return n;
    }
    let n: &'static str = alloc::string::String::from(last).leak();
    names.push(n);
    n
}

/// Start the first process, pid 1, running the file at `path` with
/// `args`. Returns its task, for the kernel to wait on.
pub fn start_first(path: &str, args: &[&str]) -> usize {
    let args: Vec<Vec<u8>> = args.iter().map(|a| a.as_bytes().into()).collect();
    let bytes = match files::read_all(path.as_bytes()) {
        Ok(bytes) => bytes,
        Err(e) => panic!("{path}: {e:?}"),
    };
    let name = intern(path.as_bytes());
    let loaded = match exec::load(name, &bytes, &args) {
        Ok(loaded) => loaded,
        Err(e) => panic!("{name}: {e}"),
    };
    let mut frame = TrapFrame {
        regs: [0; 32],      // the program starts with every register 0...
        sepc: loaded.entry, // ...at its entry point (sret jumps here)
        sstatus: csr::read!("sstatus") & !SPP | SPIE, // to U-mode
    };
    frame.regs[2] = loaded.sp; // ...and sp at argc
    // Interrupts off: the task must not run before it has a pid.
    let were_on = trap::interrupts_off();
    let task = sched::spawn_frame(name, loaded.root, frame);
    let mut t = TABLE.lock();
    let pid = t.add(0, task);
    // Chapter 9: descriptors 0, 1 and 2 are the console (fd.rs).
    t.get(pid).unwrap().files = fd::console_table();
    drop(t);
    trap::restore_interrupts(were_on);
    task
}

/// The kernel's side of the first process: wait until it is done,
/// clear it away, and return its exit code.
pub fn wait_first(task: usize) -> i32 {
    sched::wait(&[task]);
    let p = {
        let mut t = TABLE.lock_irq();
        let i = t.list.iter().position(|p| p.task == task).unwrap();
        t.list.remove(i)
    };
    sched::free(p.task);
    p.exit_code.unwrap()
}

/// clone(flags, stack, ...): only Linux's fork, flags 17 ("tell the
/// parent when this child ends") and no new stack. The child gets a
/// copy of every page and of the parent's registers, except a0: fork
/// returns 0 in the child.
pub fn fork(frame: &TrapFrame, flags: usize, stack: usize) -> isize {
    if flags != 17 || stack != 0 {
        return EINVAL;
    }
    let me = current().expect("fork: not a process");
    let (name, root, ..) = sched::task(sched::current());
    let (child_root, pages) = space::copy(root);
    let mut child = TrapFrame {
        regs: frame.regs,
        sepc: frame.sepc, // after the ecall, like the parent
        sstatus: frame.sstatus,
    };
    child.regs[10] = 0; // a0: fork's answer in the child
    let were_on = trap::interrupts_off();
    let task = sched::spawn_frame(name, child_root, child);
    let mut t = TABLE.lock();
    let pid = t.add(me, task);
    // The child starts with a copy of the descriptor table: the same
    // open files (chapter 9: Arc clones, so the offsets are shared).
    let files = t.get(me).unwrap().files.clone();
    t.get(pid).unwrap().files = files;
    drop(t);
    trap::restore_interrupts(were_on);
    if trace::on("proc") {
        println!(
            "[trace proc] pid {me} fork: child {pid}, {pages} pages copied"
        );
    }
    pid as isize
}

/// execve(path, argv, envp): replace this process's program with the
/// file `path`, started with `argv`. The old program is dropped only
/// once the new one has loaded, so a failed exec returns to it.
pub fn exec(frame: &mut TrapFrame, path: usize, argv: usize) -> isize {
    let me = current().expect("exec: not a process");
    let id = sched::current();
    let (_, old, ..) = sched::task(id);
    let Ok(path) = space::read_str(old, path, 64) else {
        return EFAULT;
    };
    let mut args = Vec::new();
    loop {
        if args.len() == 32 {
            return E2BIG;
        }
        let Ok(at) = space::read_word(old, argv + 8 * args.len()) else {
            return EFAULT;
        };
        if at == 0 {
            break; // argv ends with a null pointer
        }
        match space::read_str(old, at, 256) {
            Ok(arg) => args.push(arg),
            Err(()) => return EFAULT,
        }
    }
    // Chapter 8: the file comes from the disk. A path without a '/'
    // in front starts at / anyway (there is no current directory).
    let mut path = path;
    if path.first() != Some(&b'/') {
        path.insert(0, b'/');
    }
    let bytes = match files::read_all(&path) {
        Ok(bytes) => bytes,
        Err(files::Error::Disk) => return EIO,
        Err(files::Error::IsDir) => return EACCES,
        Err(_) => return ENOENT,
    };
    let name = intern(&path);
    let loaded = match exec::load(name, &bytes, &args) {
        Ok(loaded) => loaded,
        Err(exec::Error::ArgsTooLong) => return E2BIG,
        Err(e) => {
            println!("exec: {name}: {e}");
            return ENOEXEC;
        }
    };
    // The point of no return: switch to the new table, free the old.
    sched::set_program(id, name, loaded.root);
    paging::switch_to(loaded.root);
    let freed = space::free(old);
    *frame = TrapFrame {
        regs: [0; 32],
        sepc: loaded.entry, // sret goes to the new program's start
        sstatus: frame.sstatus, // still U-mode
    };
    frame.regs[2] = loaded.sp;
    if trace::on("proc") {
        println!(
            "[trace proc] pid {me} exec {name}: {freed} frames of the old \
             program freed"
        );
    }
    0 // a0 = 0, like every other register
}

/// exit(code): free the address space now, keep the record (a zombie)
/// until the parent waits, and wake the parent.
pub fn exit(code: i32) -> ! {
    // Off until we have switched away for good: once the parent runs,
    // it may free this task's stack, so we must be done by then.
    trap::interrupts_off();
    let me = current().expect("exit: not a process");
    let id = sched::current();
    let (name, root, ..) = sched::task(id);
    sched::set_program(id, name, paging::root());
    paging::switch_to(paging::root()); // off the table we free next
    let freed = space::free(root);
    let (wake, files) = {
        let mut t = TABLE.lock();
        let p = t.get(me).unwrap();
        p.exit_code = Some(code);
        let files = core::mem::take(&mut p.files);
        let parent = p.parent;
        // Orphans: children of an ended process now belong to init.
        let mut orphans = false;
        for child in t.list.iter_mut().filter(|c| c.parent == me) {
            child.parent = 1;
            orphans = true;
        }
        let init = if orphans {
            t.get(1).map(|p| p.task)
        } else {
            None
        };
        ([t.get(parent).map(|p| p.task), init], files)
    };
    // Chapter 9: close every descriptor, outside the table's lock (a
    // pipe's last write end wakes its reader).
    drop(files);
    if trace::on("proc") {
        println!("[trace proc] pid {me} exit({code}): {freed} frames freed");
    }
    for task in wake.into_iter().flatten() {
        sched::wake(task); // if it is blocked in wait
    }
    sched::exit()
}

/// wait4(pid, status, ...): wait for a child (any child if pid is -1)
/// to end, clear it away, and return its id. Its exit code goes into
/// `*status`, the way Linux puts it there: in bits 8 to 15.
pub fn wait(pid: isize, status: usize) -> isize {
    let me = current().expect("wait: not a process");
    let mine =
        |p: &Process| p.parent == me && (pid == -1 || p.pid as isize == pid);
    let child = loop {
        // Look and sleep with interrupts off, so that a child's exit
        // cannot come between the two (chapter 5's keyboard wait).
        let were_on = trap::interrupts_off();
        let mut t = TABLE.lock();
        if !t.list.iter().any(mine) {
            drop(t);
            trap::restore_interrupts(were_on);
            return ECHILD; // no child at all: nothing to wait for
        }
        let ended =
            t.list.iter().position(|p| mine(p) && p.exit_code.is_some());
        if let Some(i) = ended {
            let child = t.list.remove(i);
            drop(t);
            trap::restore_interrupts(were_on);
            break child;
        }
        drop(t);
        sched::block(); // until a child's exit wakes us
        trap::restore_interrupts(were_on);
    };
    sched::free(child.task); // its kernel stack, back to the heap
    let code = child.exit_code.unwrap();
    if trace::on("proc") {
        let pid = child.pid;
        println!("[trace proc] pid {me} wait: child {pid} ended, code {code}");
    }
    let word = ((code & 0xff) << 8).to_le_bytes();
    let (_, root, ..) = sched::task(sched::current());
    if status != 0 && space::write_user(root, status, &word).is_err() {
        return EFAULT;
    }
    child.pid as isize
}

/// Chapter 9: the open file behind descriptor `fd` of this process.
pub fn file(fd: usize) -> Option<Arc<File>> {
    let me = current().expect("not a process");
    let mut t = TABLE.lock_irq();
    t.get(me).unwrap().files.get(fd)?.clone()
}

/// Put `file` in the lowest free slot of this process's table and
/// return its number, or None if all slots are taken.
pub fn install(file: Arc<File>) -> Option<usize> {
    let me = current().expect("not a process");
    let mut t = TABLE.lock_irq();
    let files = &mut t.get(me).unwrap().files;
    let fd = files.iter().position(|f| f.is_none())?;
    files[fd] = Some(file);
    Some(fd)
}

/// Put `file` (or nothing) in slot `fd` and hand back what was there,
/// for the caller to drop once the table's lock is free.
pub fn replace(fd: usize, file: Option<Arc<File>>) -> Option<Arc<File>> {
    let me = current().expect("not a process");
    let mut t = TABLE.lock_irq();
    core::mem::replace(&mut t.get(me).unwrap().files[fd], file)
}

/// Ctrl-P: every process, its state and its open descriptors. Called
/// from the keyboard's interrupt, so every lock it takes is one that
/// is only ever held with interrupts off.
pub fn list() {
    let t = TABLE.lock();
    println!();
    for p in &t.list {
        let state = match (p.exit_code, sched::state(p.task)) {
            (Some(_), _) => "zombie",
            (None, s) => s.name(),
        };
        let (name, ..) = sched::task(p.task);
        let mut fds = String::new();
        for (fd, file) in p.files.iter().enumerate() {
            if let Some(file) = file {
                let what = file.describe();
                fds += &alloc::format!(" {fd}={what}");
            }
        }
        println!("pid {} {name:<9} {state:<8}{fds}", p.pid);
    }
}
