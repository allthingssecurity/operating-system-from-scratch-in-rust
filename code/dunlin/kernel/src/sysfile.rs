//! The system calls on file descriptors: read, write, close, dup3 and
//! pipe2. Each one finds the open file behind a number in the calling
//! process's table (process.rs), then does what that kind of file
//! does: the console, a file on the disk (open.rs) or a pipe.

use crate::fd::{self, File};
use crate::pipe::{self, Pipe};
use crate::{console, open, print, process, sched, space, sysnet};
use alloc::{sync::Arc, vec};

// Errors, with Linux's numbers.
const EBADF: isize = -9; // no open file with that number
const EFAULT: isize = -14; // a pointer that is not the program's
const EINVAL: isize = -22; // flags we do not have, or dup3(n, n)
const EMFILE: isize = -24; // every descriptor is taken
const EPIPE: isize = -32; // writing to a pipe nobody can read

/// The calling process's page table, for copying in and out.
fn root() -> usize {
    sched::task(sched::current()).1
}

/// read(fd, buf, len): up to `len` bytes into the program's `buf`
/// (from the console or a pipe, at most a page). 0 means the end: the
/// end of a file, Ctrl-D on the console, a pipe with no writers.
pub fn read(fd: usize, buf: usize, len: usize) -> isize {
    let Some(file) = process::file(fd) else {
        return EBADF;
    };
    let bytes = match &*file {
        File::Disk(_) => return open::read(fd, buf, len), // chapter 8
        File::Socket(id) => return sysnet::read(*id, buf, len), // ch. 10
        File::Console => console::read(len.min(pipe::SIZE)),
        File::PipeRead(p) => {
            let mut bytes = vec![0; len.min(pipe::SIZE)];
            let n = p.read(&mut bytes);
            bytes.truncate(n);
            bytes
        }
        File::PipeWrite(_) => return EBADF, // not open for reading
        File::Null => return 0,             // chapter 11: always at the end
        File::Zero => vec![0; len.min(pipe::SIZE)],
    };
    match space::copy_out(root(), buf, &bytes) {
        Ok(()) => bytes.len() as isize,
        Err(()) => EFAULT,
    }
}

/// write(fd, buf, len): the program's `len` bytes at `buf`, to the
/// console or into a pipe, a page at a time.
pub fn write(fd: usize, buf: usize, len: usize) -> isize {
    let Some(file) = process::file(fd) else {
        return EBADF;
    };
    match &*file {
        File::Disk(_) => return open::write(fd, buf, len),
        // Chapter 11: taken and forgotten. (Linux does not even look
        // at the bytes: drivers/char/mem.c, write_null.)
        File::Null | File::Zero => return len as isize,
        _ => {}
    }
    if let File::Socket(id) = &*file {
        return sysnet::write(*id, buf, len); // chapter 10
    }
    let mut chunk = vec![0; len.min(pipe::SIZE)];
    let mut done = 0;
    while done < len {
        let n = chunk.len().min(len - done);
        if space::copy_in(root(), buf + done, &mut chunk[..n]).is_err() {
            return EFAULT;
        }
        match &*file {
            File::Console => print::bytes(&chunk[..n]),
            File::PipeWrite(p) => {
                if p.write(&chunk[..n]).is_err() {
                    // Nobody will read: an error if nothing went in.
                    return if done > 0 { done as isize } else { EPIPE };
                }
            }
            File::PipeRead(_) => return EBADF, // not open for writing
            _ => unreachable!("handled above"),
        }
        done += n;
    }
    done as isize
}

/// close(fd): this number stands for nothing any more. The open file
/// itself is closed when its last descriptor goes (fd.rs).
pub fn close(fd: usize) -> isize {
    match process::replace(fd, None) {
        Some(file) => {
            drop(file); // may wake a pipe's reader: the end of the data
            0
        }
        None => EBADF,
    }
}

/// dup3(old, new, flags): make `new` stand for the same open file as
/// `old`, closing what `new` stood for before.
pub fn dup3(old: usize, new: usize, flags: usize) -> isize {
    if old == new || flags != 0 {
        return EINVAL;
    }
    if new >= fd::MAX {
        return EBADF;
    }
    let Some(file) = process::file(old) else {
        return EBADF;
    };
    drop(process::replace(new, Some(file))); // the old one, closed
    new as isize
}

/// pipe2(fds, flags): a new pipe; its read end's number goes into
/// fds[0], its write end's into fds[1], as two 32-bit integers.
pub fn pipe2(fds: usize, flags: usize) -> isize {
    if flags != 0 {
        return EINVAL;
    }
    let pipe = Arc::new(Pipe::new());
    let read = Arc::new(File::PipeRead(pipe.clone()));
    let Some(r) = process::install(read) else {
        return EMFILE;
    };
    let Some(w) = process::install(Arc::new(File::PipeWrite(pipe))) else {
        close(r);
        return EMFILE;
    };
    let mut both = [0u8; 8];
    both[..4].copy_from_slice(&(r as i32).to_le_bytes());
    both[4..].copy_from_slice(&(w as i32).to_le_bytes());
    if space::copy_out(root(), fds, &both).is_err() {
        close(r);
        close(w);
        return EFAULT;
    }
    0
}
