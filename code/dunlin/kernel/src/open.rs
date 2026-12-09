//! Open files: openat finds a file on the disk and puts it in the
//! process's descriptor table (chapter 9: fd.rs); read, write, lseek,
//! fstat and getdents64 on a file name it by that number. The calls
//! and numbers are Linux's on RISC-V.

use crate::fd::File;
use crate::lock::SpinLock;
use crate::{files, process, sched, space};
use alloc::{sync::Arc, vec::Vec};
use fs::{BLOCK, DIR, FILE};

pub const OPENAT: usize = 56;
pub const GETDENTS64: usize = 61;
pub const LSEEK: usize = 62;
pub const FSTAT: usize = 80;

/// One open file: which inode, where the next read or write starts,
/// and what the process said it would do with it.
#[derive(Clone, Copy)]
pub struct Open {
    pub inode: u32,
    offset: usize,
    can_read: bool,
    can_write: bool,
    append: bool, // every write goes to the end
}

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
const O_CLOEXEC: usize = 0o2000000; // chapter 11: close it at exec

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

/// The open file behind `fd`, if it is a file on the disk.
/// (Chapter 9: the descriptor table holds every kind; fd.rs.)
fn get(fd: usize) -> Option<Open> {
    match &*process::file(fd)? {
        File::Disk(open) => Some(*open.lock_irq()),
        _ => None,
    }
}

/// Store its new offset: every descriptor for it sees the change.
fn set(fd: usize, open: Open) {
    if let Some(file) = process::file(fd)
        && let File::Disk(o) = &*file
    {
        *o.lock_irq() = open;
    }
}

/// openat(dirfd, path, flags, mode): open (or create) the file at
/// `path` and return its number. Chapter 11: a relative path starts at
/// the current directory (dirfd AT_FDCWD); /dev/null and /dev/zero are
/// not on the disk, dunlin makes them up.
pub fn openat(dirfd: isize, path: usize, flags: usize) -> isize {
    let Ok(path) = space::read_str(root(), path, 256) else {
        return EFAULT;
    };
    if dirfd != AT_FDCWD && path.first() != Some(&b'/') {
        return EBADF; // relative to another directory: not in dunlin
    }
    let path = process::resolve(&path);
    let device = match &path[..] {
        b"/dev/null" => Some(File::Null),
        b"/dev/zero" => Some(File::Zero),
        _ => None,
    };
    if let Some(device) = device {
        return install(Arc::new(device), flags);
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
    // Chapter 9: the lowest free descriptor, 0 to 15.
    install(Arc::new(File::Disk(SpinLock::new(open))), flags)
}

/// Put `file` in the lowest free slot; chapter 11: mark it to be closed
/// at exec if the flags say O_CLOEXEC.
fn install(file: Arc<File>, flags: usize) -> isize {
    let Some(fd) = process::install(file) else {
        return EMFILE;
    };
    process::with(|p| p.cloexec &= !(1 << fd));
    if flags & O_CLOEXEC != 0 {
        process::with(|p| p.cloexec |= 1 << fd);
    }
    fd as isize
}

/// read(fd, buf, count): from the file's offset on; 0 at the end.
/// (Chapter 9: sysfile.rs sends here the descriptors for a file.)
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

/// write(fd, buf, count) to an open file (chapter 9: sysfile.rs
/// sends here the descriptors that stand for one).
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
/// stat` for riscv64 (include/uapi/asm-generic/stat.h). Chapter 11:
/// for the console, pipes and /dev files too.
pub fn fstat(fd: usize, statbuf: usize) -> isize {
    let Some(file) = process::file(fd) else {
        return EBADF;
    };
    let st = match &*file {
        File::Disk(o) => {
            let inode = o.lock_irq().inode;
            match stat_inode(inode) {
                Ok(st) => st,
                Err(e) => return e,
            }
        }
        File::PipeRead(_) | File::PipeWrite(_) => stat_bytes(0, S_IFIFO, 1, 0),
        File::Socket(_) => stat_bytes(0, S_IFSOCK | 0o777, 1, 0),
        // A character device: the console is Linux's (5, 1), /dev/null
        // (1, 3), /dev/zero (1, 5); st_rdev holds major << 8 | minor.
        File::Console => with_rdev(stat_bytes(0, S_IFCHR | 0o620, 1, 0), 0x501),
        File::Null => with_rdev(stat_bytes(0, S_IFCHR | 0o666, 1, 0), 0x103),
        File::Zero => with_rdev(stat_bytes(0, S_IFCHR | 0o666, 1, 0), 0x105),
    };
    match space::write_user(root(), statbuf, &st) {
        Ok(()) => 0,
        Err(()) => EFAULT,
    }
}

// st_mode's kinds (Linux include/uapi/linux/stat.h).
const S_IFIFO: u32 = 0o010000;
const S_IFSOCK: u32 = 0o140000;
const S_IFCHR: u32 = 0o020000;
const S_IFDIR: u32 = 0o040000;
const S_IFREG: u32 = 0o100000;

/// A `struct stat`: inode number, mode, links and size; everything
/// else (owner, times) is 0.
fn stat_bytes(ino: u32, mode: u32, links: u32, size: u64) -> [u8; 128] {
    let mut st = [0u8; 128];
    let mut put = |at: usize, bytes: &[u8]| {
        st[at..at + bytes.len()].copy_from_slice(bytes)
    };
    put(8, &(ino as u64).to_le_bytes()); // st_ino
    put(16, &mode.to_le_bytes()); // st_mode
    put(20, &links.to_le_bytes()); // st_nlink
    put(48, &size.to_le_bytes()); // st_size
    put(56, &(BLOCK as u32).to_le_bytes()); // st_blksize
    let sectors = size.div_ceil(BLOCK as u64) * 8;
    put(64, &sectors.to_le_bytes()); // st_blocks, in 512-byte units
    st
}

fn with_rdev(mut st: [u8; 128], rdev: u64) -> [u8; 128] {
    st[32..40].copy_from_slice(&rdev.to_le_bytes()); // st_rdev
    st
}

/// The `struct stat` of inode `n`. dunlinfs keeps no owner, no
/// permissions and no times: every file says rwxr-xr-x, owned by user
/// 0, last changed at time 0 (1 January 1970).
pub fn stat_inode(n: u32) -> Result<[u8; 128], isize> {
    let inode = files::stat(n).map_err(errno)?;
    let mode = match inode.kind {
        DIR => S_IFDIR | 0o755,
        FILE => S_IFREG | 0o755,
        _ => 0,
    };
    let (links, size) = (inode.links as u32, inode.size as u64);
    Ok(stat_bytes(n, mode, links, size))
}

/// Chapter 11: the inode at a path from a program, for newfstatat,
/// faccessat and chdir.
pub fn lookup(path: usize) -> Result<u32, isize> {
    let path = space::read_str(root(), path, 256).map_err(|_| EFAULT)?;
    files::lookup(&process::resolve(&path)).map_err(errno)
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

/// Chapter 11: the inode behind `fd`, if it is a file (for mmap).
pub fn inode_of(fd: usize) -> Option<u32> {
    get(fd).map(|o| o.inode)
}
