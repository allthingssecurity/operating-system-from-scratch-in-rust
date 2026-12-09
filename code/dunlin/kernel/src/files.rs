//! Files on the disk: dunlin's filesystem (its layout is the `fs`
//! crate, which mkfs uses too). Find a file by its path, read it,
//! create one, write to it. Every change goes to the disk at once,
//! one block at a time; there is no copy of the disk kept in RAM.
//! (Chapter 7's table of programs inside the kernel image is gone:
//! exec reads /bin from here.)

use crate::lock::{SleepLock, SpinLock};
use crate::{println, trace, virtio};
use alloc::{boxed::Box, vec, vec::Vec};
use fs::{BLOCK, DIR, DIRENT_SIZE, DirEntry, FILE, Inode, ROOT, Slot};
use fs::{SECTORS_PER_BLOCK, Superblock};

#[derive(Debug, PartialEq)]
pub enum Error {
    NotFound,
    NotDir,  // a name in the middle of a path is a file
    IsDir,   // a directory where a file is needed
    Exists,  // create: the name is taken
    NoSpace, // no free block or inode
    TooBig,  // past the largest file (about 4 MiB)
    BadName, // a path that is not absolute, or a name too long
    Disk,    // the disk said no, or a block number is off the disk
}

/// The superblock, read once at boot.
static SUPER: SpinLock<Option<Superblock>> = SpinLock::new(None);

/// One filesystem call at a time: each one may sleep on the disk, and
/// two creates in one directory must not pick the same free entry.
static LOCK: SleepLock = SleepLock::new();

/// Run `f` holding the filesystem's lock.
fn locked<T>(f: impl FnOnce() -> T) -> T {
    LOCK.acquire();
    let result = f();
    LOCK.release();
    result
}

fn sb() -> Superblock {
    SUPER.lock_irq().expect("no filesystem")
}

type Block = Box<[u8]>;

fn read_block(n: u32) -> Result<Block, Error> {
    let mut b = vec![0u8; BLOCK].into_boxed_slice();
    let sector = n as u64 * SECTORS_PER_BLOCK as u64;
    virtio::read(sector, &mut b).map_err(|_| Error::Disk)?;
    Ok(b)
}

fn write_block(n: u32, b: &[u8]) -> Result<(), Error> {
    let sector = n as u64 * SECTORS_PER_BLOCK as u64;
    virtio::write(sector, b).map_err(|_| Error::Disk)
}

/// Read block 0 and check that it is ours.
pub fn mount() -> Result<Superblock, fs::Error> {
    let b = read_block(0).map_err(|_| fs::Error::NotOurs)?;
    let s = Superblock::read(&b)?;
    println!(
        "fs: {} blocks of {BLOCK} bytes: bitmap at {}, {} inodes at {}-{}, \
         data from {}",
        s.blocks,
        s.bitmap,
        s.inodes,
        s.inode_start,
        s.data_start - 1,
        s.data_start
    );
    *SUPER.lock_irq() = Some(s);
    Ok(s)
}

pub fn inode(n: u32) -> Result<Inode, Error> {
    let s = sb();
    if n == 0 || n >= s.inodes {
        return Err(Error::Disk);
    }
    let (block, at) = s.inode_at(n);
    Ok(Inode::read(&read_block(block)?[at..]))
}

fn put_inode(n: u32, inode: &Inode) -> Result<(), Error> {
    let (block, at) = sb().inode_at(n);
    let mut b = read_block(block)?;
    inode.write(&mut b[at..]);
    write_block(block, &b)
}

/// Take a free block: mark it in the bitmap, fill it with zeros.
fn alloc_block() -> Result<u32, Error> {
    let s = sb();
    let mut bitmap = read_block(s.bitmap)?;
    let (from, to) = (s.data_start as usize, s.blocks as usize);
    let n = fs::find_free(&bitmap, from, to).ok_or(Error::NoSpace)?;
    fs::set_used(&mut bitmap, n, true);
    // The bitmap first: if the machine stops before the inode points
    // at the block, the block is lost, never handed out twice.
    write_block(s.bitmap, &bitmap)?;
    write_block(n as u32, &vec![0u8; BLOCK])?;
    Ok(n as u32)
}

fn free_block(n: u32) -> Result<(), Error> {
    let s = sb();
    let mut bitmap = read_block(s.bitmap)?;
    fs::set_used(&mut bitmap, n as usize, false);
    write_block(s.bitmap, &bitmap)
}

/// Block number `i` of a file: from the inode's 12 direct numbers, or
/// from its indirect block. 0 means "none yet"; with `grow`, a fresh
/// block is taken instead (and the inode changed: the caller saves it).
fn block_of(inode: &mut Inode, i: usize, grow: bool) -> Result<u32, Error> {
    let s = sb();
    let checked = |b: u32| {
        if b != 0 && (b < s.data_start || b >= s.blocks) {
            Err(Error::Disk) // a number that points off the data area
        } else {
            Ok(b)
        }
    };
    match fs::slot(i) {
        Slot::Direct(d) => {
            if inode.direct[d] == 0 && grow {
                inode.direct[d] = alloc_block()?;
            }
            checked(inode.direct[d])
        }
        Slot::Indirect(j) => {
            if inode.indirect == 0 {
                if !grow {
                    return Ok(0);
                }
                inode.indirect = alloc_block()?;
            }
            let at = checked(inode.indirect)?;
            let mut table = read_block(at)?;
            let mut b = fs::indirect_entry(&table, j);
            if b == 0 && grow {
                b = alloc_block()?;
                fs::set_indirect_entry(&mut table, j, b);
                write_block(at, &table)?;
            }
            checked(b)
        }
        Slot::TooFar => Err(Error::TooBig),
    }
}

/// Up to `buf.len()` bytes of inode `n` from `offset` on. Returns how
/// many: fewer at the end of the file, 0 past it.
fn read_inode(n: u32, offset: usize, buf: &mut [u8]) -> Result<usize, Error> {
    let mut inode = inode(n)?;
    let end = (offset + buf.len()).min(inode.size as usize);
    let mut at = offset;
    while at < end {
        let b = block_of(&mut inode, at / BLOCK, false)?;
        let within = at % BLOCK;
        let len = (BLOCK - within).min(end - at);
        let dst = &mut buf[at - offset..at - offset + len];
        if b == 0 {
            dst.fill(0); // a hole: never written, reads as zeros
        } else {
            dst.copy_from_slice(&read_block(b)?[within..within + len]);
        }
        at += len;
    }
    Ok(end.saturating_sub(offset))
}

/// Write `data` into inode `n` at `offset`, taking blocks as needed.
fn write_inode(n: u32, offset: usize, data: &[u8]) -> Result<usize, Error> {
    let mut inode = inode(n)?;
    let end = offset + data.len();
    if end > fs::MAX_FILE {
        return Err(Error::TooBig);
    }
    let mut at = offset;
    while at < end {
        let b = block_of(&mut inode, at / BLOCK, true)?;
        let within = at % BLOCK;
        let len = (BLOCK - within).min(end - at);
        let mut block = if len == BLOCK {
            vec![0u8; BLOCK].into_boxed_slice() // all of it: no read
        } else {
            read_block(b)?
        };
        block[within..within + len]
            .copy_from_slice(&data[at - offset..at - offset + len]);
        write_block(b, &block)?;
        at += len;
    }
    inode.size = inode.size.max(end as u32);
    put_inode(n, &inode)?; // last: the new size, once the bytes are there
    Ok(data.len())
}

/// The inode that `name` stands for in directory `dir`.
fn dir_find(dir: u32, name: &[u8]) -> Result<Option<u32>, Error> {
    let size = inode(dir)?.size as usize;
    let mut b = [0u8; DIRENT_SIZE];
    for at in (0..size).step_by(DIRENT_SIZE) {
        read_inode(dir, at, &mut b)?;
        let e = DirEntry::read(&b);
        if e.inode != 0 && e.name == name {
            return Ok(Some(e.inode));
        }
    }
    Ok(None)
}

/// Walk an absolute path one name at a time, from the root directory.
fn walk(path: &[u8]) -> Result<u32, Error> {
    let names = fs::names(path).map_err(|_| Error::BadName)?;
    let mut at = ROOT;
    let show = trace::on("fs");
    if show {
        println!("[trace fs] lookup {}", Shown(path));
        println!("[trace fs]   / is inode {ROOT}");
    }
    for name in names {
        if inode(at)?.kind != DIR {
            return Err(Error::NotDir);
        }
        let found = dir_find(at, name)?;
        if show {
            match found {
                Some(n) => println!(
                    "[trace fs]   {:?} in inode {at}: inode {n}",
                    Shown(name)
                ),
                None => println!(
                    "[trace fs]   {:?} in inode {at}: not there",
                    Shown(name)
                ),
            }
        }
        at = found.ok_or(Error::NotFound)?;
    }
    Ok(at)
}

/// A path's inode number.
pub fn lookup(path: &[u8]) -> Result<u32, Error> {
    locked(|| walk(path))
}

/// Make an empty file at `path`, whose directory must exist.
pub fn create(path: &[u8]) -> Result<u32, Error> {
    locked(|| {
        let (dir, name) = fs::split_last(path).map_err(|_| Error::BadName)?;
        let dir = walk(dir)?;
        if inode(dir)?.kind != DIR {
            return Err(Error::NotDir);
        }
        if dir_find(dir, name)?.is_some() {
            return Err(Error::Exists);
        }
        // A free inode: kind FREE in the inode table.
        let n = (ROOT + 1..sb().inodes)
            .find(|&n| inode(n).is_ok_and(|i| i.kind == fs::FREE))
            .ok_or(Error::NoSpace)?;
        let new = Inode {
            kind: FILE,
            links: 1,
            ..Default::default()
        };
        put_inode(n, &new)?;
        // A free entry in the directory (inode 0), or one past the end.
        let size = inode(dir)?.size as usize;
        let mut b = [0u8; DIRENT_SIZE];
        let mut at = size;
        for off in (0..size).step_by(DIRENT_SIZE) {
            read_inode(dir, off, &mut b)?;
            if DirEntry::read(&b).inode == 0 {
                at = off;
                break;
            }
        }
        fs::write_dirent(&mut b, n, name).map_err(|_| Error::BadName)?;
        write_inode(dir, at, &b)?;
        if trace::on("fs") {
            println!("[trace fs] create {}: inode {n}", Shown(path));
        }
        Ok(n)
    })
}

pub fn read(n: u32, offset: usize, buf: &mut [u8]) -> Result<usize, Error> {
    locked(|| read_inode(n, offset, buf))
}

pub fn write(n: u32, offset: usize, data: &[u8]) -> Result<usize, Error> {
    locked(|| write_inode(n, offset, data))
}

pub fn stat(n: u32) -> Result<Inode, Error> {
    locked(|| inode(n))
}

/// Empty a file: give its blocks back, size 0.
pub fn truncate(n: u32) -> Result<(), Error> {
    locked(|| {
        let mut inode = inode(n)?;
        let blocks = (inode.size as usize).div_ceil(BLOCK);
        for i in 0..blocks {
            let b = block_of(&mut inode, i, false)?;
            if b != 0 {
                free_block(b)?;
            }
        }
        if inode.indirect != 0 {
            free_block(inode.indirect)?;
        }
        inode.direct = [0; fs::DIRECT];
        inode.indirect = 0;
        inode.size = 0;
        put_inode(n, &inode)
    })
}

/// A whole file, for exec.
pub fn read_all(path: &[u8]) -> Result<Vec<u8>, Error> {
    locked(|| {
        let n = walk(path)?;
        let size = inode(n)?.size as usize;
        if inode(n)?.kind != FILE {
            return Err(Error::IsDir);
        }
        let mut bytes = vec![0u8; size];
        read_inode(n, 0, &mut bytes)?;
        Ok(bytes)
    })
}

/// One entry of a directory, for getdents64.
pub struct Entry {
    pub inode: u32,
    pub name: Vec<u8>,
    pub kind: u16,   // FILE or DIR
    pub next: usize, // where the next entry starts
}

/// Directory `dir`'s first used entry at byte `offset` or after it, or
/// None at the end.
pub fn dir_entry(dir: u32, offset: usize) -> Result<Option<Entry>, Error> {
    locked(|| {
        let size = inode(dir)?.size as usize;
        let mut b = [0u8; DIRENT_SIZE];
        for at in (offset..size).step_by(DIRENT_SIZE) {
            read_inode(dir, at, &mut b)?;
            let e = DirEntry::read(&b);
            if e.inode != 0 {
                return Ok(Some(Entry {
                    inode: e.inode,
                    name: e.name.into(),
                    kind: inode(e.inode)?.kind,
                    next: at + DIRENT_SIZE,
                }));
            }
        }
        Ok(None)
    })
}

/// A path or name for a trace line: as text where it is text.
struct Shown<'a>(&'a [u8]);

impl core::fmt::Display for Shown<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        for &c in self.0 {
            write!(f, "{}", c as char)?;
        }
        Ok(())
    }
}

impl core::fmt::Debug for Shown<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        write!(f, "\"{self}\"")
    }
}
