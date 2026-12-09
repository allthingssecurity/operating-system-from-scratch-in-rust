//! Open files: each process keeps a small table of the files it has
//! opened, and openat answers with a number for one of them, starting
//! at 3 (1 is still the console, as in chapter 6). read, write, lseek,
//! fstat, getdents64 and close name the file by that number. The calls
//! and numbers are Linux's on RISC-V.

use crate::{files, process, sched, space};
use alloc::vec::Vec;
use fs::{BLOCK, DIR, FILE};

pub const OPENAT: usize = 56;
pub const CLOSE: usize = 57;
pub const GETDENTS64: usize = 61;
pub const LSEEK: usize = 62;
pub const READ: usize = 63;
pub const FSTAT: usize = 80;

/// One open file: which inode, where the next read or write starts,
/// and what the process said it would do with it.
#[derive(Clone, Copy)]
pub struct Open {
    inode: u32,
    offset: usize,
    can_read: bool,
    can_write: bool,
    append: bool, // every write goes to the end
}

/// The numbers of open files start here; 1 is the console.
const FIRST: usize = 3;
/// At most this many open files per process.
const MAX_OPEN: usize = 16;
/// At most this many bytes per read or write call.
const MAX_IO: usize = 64 * 1024;

// openat's flags (Linux include/uapi/asm-generic/fcntl.h).
const AT_FDCWD: isize = -100; // "the current directory": here, /
const ACCESS: usize = 3; // 0 read only, 1 write only, 2 both
const O_CREAT: usize = 0o100;
const O_EXCL: usize = 0o200;
const O_TRUNC: usize = 0o1000;
const O_APPEND: usize = 0o2000;
const O_DIRECTORY: usize = 0o200000;

// Errors, with Linux's numbers.
const ENOENT: isize = -2;
const EIO: isize = -5;
const EBADF: isize = -9;
const EFAULT: isize = -14;
const EEXIST: isize = -17;
const ENOTDIR: isize = -20;
const EISDIR: isize = -21;
const EINVAL: isize = -22;
const EMFILE: isize = -24;
const EFBIG: isize = -27;
const ENOSPC: isize = -28;
const ENAMETOOLONG: isize = -36;

fn errno(e: files::Error) -> isize {
    match e {
        files::Error::NotFound => ENOENT,
        files::Error::NotDir => ENOTDIR,
        files::Error::IsDir => EISDIR,
        files::Error::Exists => EEXIST,
        files::Error::NoSpace => ENOSPC,
        files::Error::TooBig => EFBIG,
        files::Error::BadName => ENAMETOOLONG,
        files::Error::Disk => EIO,
    }
}

fn root() -> usize {
    sched::task(sched::current()).1
}

/// The open file behind `fd`, if there is one.
fn get(fd: usize) -> Option<Open> {
    let i = fd.checked_sub(FIRST)?;
    process::files(|t| t.get(i).copied().flatten())
}

fn set(fd: usize, open: Open) {
    process::files(|t| t[fd - FIRST] = Some(open));
}

/// openat(dirfd, path, flags, mode): open (or create) the file at
/// `path` and return its number. Every path starts at / (there is no
/// current directory yet), so dirfd must be AT_FDCWD.
pub fn openat(dirfd: isize, path: usize, flags: usize) -> isize {
    if dirfd != AT_FDCWD {
        return EBADF;
    }
    let Ok(mut path) = space::read_str(root(), path, 256) else {
        return EFAULT;
    };
    if path.first() != Some(&b'/') {
        path.insert(0, b'/');
    }
    let inode = match files::lookup(&path) {
        Ok(_) if flags & O_CREAT != 0 && flags & O_EXCL != 0 => {
            return EEXIST;
        }
        Ok(n) => n,
        Err(files::Error::NotFound) if flags & O_CREAT != 0 => {
            match files::create(&path) {
                Ok(n) => n,
                Err(e) => return errno(e),
            }
        }
        Err(e) => return errno(e),
    };
    let kind = match files::stat(inode) {
        Ok(i) => i.kind,
        Err(e) => return errno(e),
    };
    let access = flags & ACCESS;
    let open = Open {
        inode,
        offset: 0,
        can_read: access != 1,
        can_write: access != 0,
        append: flags & O_APPEND != 0,
    };
    if kind == DIR && open.can_write {
        return EISDIR;
    }
    if kind != DIR && flags & O_DIRECTORY != 0 {
        return ENOTDIR;
    }
    if flags & O_TRUNC != 0
        && open.can_write
        && let Err(e) = files::truncate(inode)
    {
        return errno(e);
    }
    // The lowest free slot.
    process::files(|t| {
        let i = match t.iter().position(|o| o.is_none()) {
            Some(i) => i,
            None if t.len() < MAX_OPEN => {
                t.push(None);
                t.len() - 1
            }
            None => return EMFILE,
        };
        t[i] = Some(open);
        (FIRST + i) as isize
    })
}

pub fn close(fd: usize) -> isize {
    let Some(i) = fd.checked_sub(FIRST) else {
        return EBADF;
    };
    process::files(|t| match t.get_mut(i) {
        Some(slot @ Some(_)) => {
            *slot = None;
            0
        }
        _ => EBADF,
    })
}

/// read(fd, buf, count): from the file's offset on; 0 at the end.
pub fn read(fd: usize, buf: usize, count: usize) -> isize {
    let Some(mut open) = get(fd) else {
        return EBADF;
    };
    if !open.can_read {
        return EBADF;
    }
    match files::stat(open.inode) {
        Ok(i) if i.kind == DIR => return EISDIR,
        Ok(_) => {}
        Err(e) => return errno(e),
    }
    let mut bytes = alloc::vec![0u8; count.min(MAX_IO)];
    let n = match files::read(open.inode, open.offset, &mut bytes) {
        Ok(n) => n,
        Err(e) => return errno(e),
    };
    if space::write_user(root(), buf, &bytes[..n]).is_err() {
        return EFAULT;
    }
    open.offset += n;
    set(fd, open);
    n as isize
}

/// write(fd, buf, count) to an open file (syscall.rs keeps 1, the
/// console).
pub fn write(fd: usize, buf: usize, count: usize) -> isize {
    let Some(mut open) = get(fd) else {
        return EBADF;
    };
    if !open.can_write {
        return EBADF;
    }
    let Ok(bytes) = space::read_user(root(), buf, count.min(MAX_IO)) else {
        return EFAULT;
    };
    if open.append {
        match files::stat(open.inode) {
            Ok(i) => open.offset = i.size as usize,
            Err(e) => return errno(e),
        }
    }
    match files::write(open.inode, open.offset, &bytes) {
        Ok(n) => {
            open.offset += n;
            set(fd, open);
            n as isize
        }
        Err(e) => errno(e),
    }
}

/// lseek(fd, offset, whence): move the offset to `offset` from the
/// start (0), from where it is (1) or from the end (2).
pub fn lseek(fd: usize, offset: isize, whence: usize) -> isize {
    let Some(mut open) = get(fd) else {
        return EBADF;
    };
    let base = match whence {
        0 => 0,
        1 => open.offset as isize,
        2 => match files::stat(open.inode) {
            Ok(i) => i.size as isize,
            Err(e) => return errno(e),
        },
        _ => return EINVAL,
    };
    let Some(at) = base.checked_add(offset).filter(|&a| a >= 0) else {
        return EINVAL;
    };
    open.offset = at as usize;
    set(fd, open);
    at
}

/// fstat(fd, statbuf): the file's facts, in Linux's 128-byte `struct
/// stat` for riscv64 (include/uapi/asm-generic/stat.h).
pub fn fstat(fd: usize, statbuf: usize) -> isize {
    let Some(open) = get(fd) else {
        return EBADF;
    };
    let inode = match files::stat(open.inode) {
        Ok(i) => i,
        Err(e) => return errno(e),
    };
    let mode: u32 = match inode.kind {
        DIR => 0o040755,  // S_IFDIR, rwxr-xr-x
        FILE => 0o100644, // S_IFREG, rw-r--r--
        _ => 0,
    };
    let mut st = [0u8; 128];
    let mut put = |at: usize, bytes: &[u8]| {
        st[at..at + bytes.len()].copy_from_slice(bytes)
    };
    put(8, &(open.inode as u64).to_le_bytes()); // st_ino
    put(16, &mode.to_le_bytes()); // st_mode
    put(20, &(inode.links as u32).to_le_bytes()); // st_nlink
    put(48, &(inode.size as u64).to_le_bytes()); // st_size
    put(56, &(BLOCK as u32).to_le_bytes()); // st_blksize
    let sectors = (inode.size as u64).div_ceil(BLOCK as u64) * 8;
    put(64, &sectors.to_le_bytes()); // st_blocks, in 512-byte units
    match space::write_user(root(), statbuf, &st) {
        Ok(()) => 0,
        Err(()) => EFAULT,
    }
}

/// getdents64(fd, buf, count): as many directory entries as fit, in
/// Linux's `struct linux_dirent64`: inode (8 bytes), the offset of the
/// next entry (8), this record's length (2), its type (1), the name and
/// a 0 byte, padded to a multiple of 8. Returns the bytes filled; 0 at
/// the end of the directory.
pub fn getdents64(fd: usize, buf: usize, count: usize) -> isize {
    let Some(mut open) = get(fd) else {
        return EBADF;
    };
    let mut out: Vec<u8> = Vec::new();
    loop {
        let entry = match files::dir_entry(open.inode, open.offset) {
            Ok(e) => e,
            Err(files::Error::Disk) => return EIO,
            Err(_) => return ENOTDIR,
        };
        let Some(files::Entry {
            inode,
            name,
            kind,
            next,
        }) = entry
        else {
            break;
        };
        let len = (19 + name.len() + 1).next_multiple_of(8);
        if out.len() + len > count.min(MAX_IO) {
            if out.is_empty() {
                return EINVAL; // not even one fits
            }
            break;
        }
        let dtype: u8 = if kind == DIR { 4 } else { 8 }; // DT_DIR, DT_REG
        out.extend((inode as u64).to_le_bytes());
        out.extend((next as u64).to_le_bytes());
        out.extend((len as u16).to_le_bytes());
        out.push(dtype);
        out.extend(&name);
        out.resize(out.len() + len - 19 - name.len(), 0);
        open.offset = next;
    }
    if space::write_user(root(), buf, &out).is_err() {
        return EFAULT;
    }
    set(fd, open);
    out.len() as isize
}
