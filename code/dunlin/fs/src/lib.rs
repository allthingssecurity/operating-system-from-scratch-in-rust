//! dunlin's filesystem, as bytes on the disk: where each part lives
//! and what each field means. Pure logic on byte slices, so the kernel
//! (which reads it) and mkfs on your computer (which writes it) share
//! one description, and `cargo test` checks it on your computer.
//!
//! The disk is cut into 4 KiB blocks:
//!
//!   block 0             the superblock: what is where
//!   block 1             the bitmap: one bit per block, 1 = in use
//!   blocks 2..data      the inodes, 64 bytes each, 64 to a block
//!   blocks data..end    file and directory contents
//!
//! The design is xv6's, made smaller: 12 direct block numbers and one
//! indirect block per inode, and directories as files of 32-byte
//! entries.

#![cfg_attr(not(test), no_std)]

/// One block: 4 KiB, eight 512-byte sectors.
pub const BLOCK: usize = 4096;
pub const SECTOR: usize = 512;
pub const SECTORS_PER_BLOCK: usize = BLOCK / SECTOR;

/// The first 8 bytes of block 0 on every dunlin disk.
pub const MAGIC: [u8; 8] = *b"dunlinfs";

pub const INODE_SIZE: usize = 64;
pub const INODES_PER_BLOCK: usize = BLOCK / INODE_SIZE;
/// Inode 0 means "no inode"; the root directory is inode 1.
pub const ROOT: u32 = 1;

/// Block numbers in an inode, and in its one indirect block.
pub const DIRECT: usize = 12;
pub const PER_INDIRECT: usize = BLOCK / 4;
/// The largest file: (12 + 1024) blocks of 4 KiB, about 4 MiB.
pub const MAX_FILE: usize = (DIRECT + PER_INDIRECT) * BLOCK;

pub const DIRENT_SIZE: usize = 32;
pub const NAME_MAX: usize = DIRENT_SIZE - 4;

/// What an inode holds.
pub const FREE: u16 = 0;
pub const FILE: u16 = 1;
pub const DIR: u16 = 2;

#[derive(Debug, PartialEq)]
pub enum Error {
    NotOurs,     // block 0 does not start with MAGIC
    BadLayout,   // the superblock's numbers do not add up
    BadName,     // empty, too long, or with a '/' or 0 byte
    NotAbsolute, // a path that does not start with '/'
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn put_u32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// Block 0: the disk's table of contents.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Superblock {
    pub blocks: u32,      // blocks on the disk
    pub inodes: u32,      // inodes in the inode table
    pub bitmap: u32,      // the block holding the bitmap
    pub inode_start: u32, // the first block of inodes
    pub data_start: u32,  // the first block for contents
}

impl Superblock {
    /// The layout for a disk of `blocks` blocks with `inodes` inodes.
    pub fn new(blocks: u32, inodes: u32) -> Superblock {
        let inode_blocks = (inodes as usize).div_ceil(INODES_PER_BLOCK);
        Superblock {
            blocks,
            inodes,
            bitmap: 1,
            inode_start: 2,
            data_start: 2 + inode_blocks as u32,
        }
    }

    pub fn read(b: &[u8]) -> Result<Superblock, Error> {
        if b[..8] != MAGIC {
            return Err(Error::NotOurs);
        }
        let s = Superblock {
            blocks: u32_at(b, 8),
            inodes: u32_at(b, 12),
            bitmap: u32_at(b, 16),
            inode_start: u32_at(b, 20),
            data_start: u32_at(b, 24),
        };
        // One bitmap block covers BLOCK * 8 blocks; the parts must come
        // in order and fit on the disk.
        let inode_blocks = (s.inodes as usize).div_ceil(INODES_PER_BLOCK);
        let ok = s.blocks as usize <= BLOCK * 8
            && s.bitmap == 1
            && s.inode_start == 2
            && s.data_start as usize == 2 + inode_blocks
            && s.data_start < s.blocks;
        if ok { Ok(s) } else { Err(Error::BadLayout) }
    }

    pub fn write(&self, b: &mut [u8]) {
        b[..8].copy_from_slice(&MAGIC);
        put_u32(b, 8, self.blocks);
        put_u32(b, 12, self.inodes);
        put_u32(b, 16, self.bitmap);
        put_u32(b, 20, self.inode_start);
        put_u32(b, 24, self.data_start);
    }

    /// Where inode `n` lives: its block, and its offset in that block.
    pub fn inode_at(&self, n: u32) -> (u32, usize) {
        let n = n as usize;
        let block = self.inode_start as usize + n / INODES_PER_BLOCK;
        (block as u32, n % INODES_PER_BLOCK * INODE_SIZE)
    }
}

/// One file's record: what it is, how long, and which blocks hold its
/// bytes. 64 bytes on the disk:
///
///   0  kind (u16)   2  links (u16)   4  size (u32)
///   8  direct[12] (u32 each)        56  indirect (u32)   60  unused
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Inode {
    pub kind: u16,
    pub links: u16, // how many directory entries name it
    pub size: u32,  // in bytes
    pub direct: [u32; DIRECT], // block numbers; 0 = none yet
    pub indirect: u32, // a block of 1024 more block numbers, or 0
}

impl Inode {
    pub fn read(b: &[u8]) -> Inode {
        let mut direct = [0; DIRECT];
        for (i, d) in direct.iter_mut().enumerate() {
            *d = u32_at(b, 8 + 4 * i);
        }
        Inode {
            kind: u16::from_le_bytes([b[0], b[1]]),
            links: u16::from_le_bytes([b[2], b[3]]),
            size: u32_at(b, 4),
            direct,
            indirect: u32_at(b, 56),
        }
    }

    pub fn write(&self, b: &mut [u8]) {
        b[..INODE_SIZE].fill(0);
        b[0..2].copy_from_slice(&self.kind.to_le_bytes());
        b[2..4].copy_from_slice(&self.links.to_le_bytes());
        put_u32(b, 4, self.size);
        for (i, d) in self.direct.iter().enumerate() {
            put_u32(b, 8 + 4 * i, *d);
        }
        put_u32(b, 56, self.indirect);
    }
}

/// Where the n-th block of a file is written down.
#[derive(Debug, PartialEq)]
pub enum Slot {
    Direct(usize),   // inode.direct[i]
    Indirect(usize), // entry i of the indirect block
    TooFar,          // past MAX_FILE
}

pub fn slot(n: usize) -> Slot {
    if n < DIRECT {
        Slot::Direct(n)
    } else if n < DIRECT + PER_INDIRECT {
        Slot::Indirect(n - DIRECT)
    } else {
        Slot::TooFar
    }
}

/// Entry `i` of an indirect block.
pub fn indirect_entry(b: &[u8], i: usize) -> u32 {
    u32_at(b, 4 * i)
}

pub fn set_indirect_entry(b: &mut [u8], i: usize, block: u32) {
    put_u32(b, 4 * i, block);
}

/// One directory entry: a name and the inode it stands for. 32 bytes:
/// the inode number (u32), then the name, padded with 0 bytes.
#[derive(Debug, PartialEq)]
pub struct DirEntry<'a> {
    pub inode: u32, // 0: an unused entry
    pub name: &'a [u8],
}

impl DirEntry<'_> {
    pub fn read(b: &[u8]) -> DirEntry<'_> {
        let name = &b[4..DIRENT_SIZE];
        let len = name.iter().position(|&c| c == 0).unwrap_or(NAME_MAX);
        DirEntry {
            inode: u32_at(b, 0),
            name: &name[..len],
        }
    }
}

pub fn write_dirent(
    b: &mut [u8],
    inode: u32,
    name: &[u8],
) -> Result<(), Error> {
    check_name(name)?;
    b[..DIRENT_SIZE].fill(0);
    put_u32(b, 0, inode);
    b[4..4 + name.len()].copy_from_slice(name);
    Ok(())
}

/// A name in a directory: 1 to 28 bytes, no '/' and no 0 byte.
pub fn check_name(name: &[u8]) -> Result<(), Error> {
    let ok = !name.is_empty()
        && name.len() <= NAME_MAX
        && !name.iter().any(|&c| c == b'/' || c == 0);
    if ok { Ok(()) } else { Err(Error::BadName) }
}

/// The names in an absolute path, in order: "/bin/ls" gives "bin",
/// "ls". Empty parts ("//") are skipped, as Linux does.
pub fn names(path: &[u8]) -> Result<impl Iterator<Item = &[u8]>, Error> {
    if path.first() != Some(&b'/') {
        return Err(Error::NotAbsolute);
    }
    Ok(path.split(|&c| c == b'/').filter(|n| !n.is_empty()))
}

/// The last name of a path and the path of its directory:
/// "/notes.txt" gives ("/", "notes.txt").
pub fn split_last(path: &[u8]) -> Result<(&[u8], &[u8]), Error> {
    if path.first() != Some(&b'/') {
        return Err(Error::NotAbsolute);
    }
    let end = path
        .iter()
        .rposition(|&c| c != b'/')
        .ok_or(Error::BadName)?;
    let path = &path[..=end];
    let slash = path.iter().rposition(|&c| c == b'/').unwrap();
    let name = &path[slash + 1..];
    check_name(name)?;
    let dir = if slash == 0 {
        &path[..1]
    } else {
        &path[..slash]
    };
    Ok((dir, name))
}

/// The bitmap: bit n (byte n / 8, bit n % 8) is 1 if block n is used.
pub fn is_used(bitmap: &[u8], n: usize) -> bool {
    bitmap[n / 8] >> (n % 8) & 1 == 1
}

pub fn set_used(bitmap: &mut [u8], n: usize, used: bool) {
    if used {
        bitmap[n / 8] |= 1 << (n % 8);
    } else {
        bitmap[n / 8] &= !(1 << (n % 8));
    }
}

/// The first free block in `from..to`, if any.
pub fn find_free(bitmap: &[u8], from: usize, to: usize) -> Option<usize> {
    (from..to).find(|&n| !is_used(bitmap, n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn superblock_round_trip() {
        let s = Superblock::new(2048, 128);
        assert_eq!(s.data_start, 4); // 128 inodes: two blocks
        let mut b = [0u8; BLOCK];
        s.write(&mut b);
        assert_eq!(&b[..8], b"dunlinfs");
        assert_eq!(Superblock::read(&b), Ok(s));
    }

    #[test]
    fn a_disk_that_is_not_ours() {
        let b = [0u8; BLOCK];
        assert_eq!(Superblock::read(&b), Err(Error::NotOurs));
        let mut b = [0u8; BLOCK];
        Superblock::new(2048, 128).write(&mut b);
        b[24] = 9; // data_start does not follow the inodes
        assert_eq!(Superblock::read(&b), Err(Error::BadLayout));
    }

    #[test]
    fn inode_round_trip_and_place() {
        let mut i = Inode {
            kind: FILE,
            links: 1,
            size: 70_000,
            indirect: 77,
            ..Default::default()
        };
        i.direct[11] = 42;
        let mut b = [0u8; INODE_SIZE];
        i.write(&mut b);
        assert_eq!(Inode::read(&b), i);
        let s = Superblock::new(2048, 128);
        assert_eq!(s.inode_at(1), (2, 64));
        assert_eq!(s.inode_at(64), (3, 0));
    }

    #[test]
    fn block_slots() {
        assert_eq!(slot(0), Slot::Direct(0));
        assert_eq!(slot(11), Slot::Direct(11));
        assert_eq!(slot(12), Slot::Indirect(0));
        assert_eq!(slot(1035), Slot::Indirect(1023));
        assert_eq!(slot(1036), Slot::TooFar);
        assert_eq!(MAX_FILE, 4_243_456);
    }

    #[test]
    fn dirent_round_trip() {
        let mut b = [0u8; DIRENT_SIZE];
        write_dirent(&mut b, 5, b"hello.txt").unwrap();
        let e = DirEntry::read(&b);
        assert_eq!((e.inode, e.name), (5, &b"hello.txt"[..]));
        let long = [b'a'; 29];
        assert_eq!(write_dirent(&mut b, 5, &long), Err(Error::BadName));
        assert_eq!(write_dirent(&mut b, 5, b"a/b"), Err(Error::BadName));
    }

    #[test]
    fn paths() {
        let v: Vec<_> = names(b"/bin//ls").unwrap().collect();
        assert_eq!(v, [&b"bin"[..], b"ls"]);
        assert_eq!(names(b"/").unwrap().count(), 0);
        assert!(names(b"bin/ls").is_err());
        assert_eq!(
            split_last(b"/notes.txt"),
            Ok((&b"/"[..], &b"notes.txt"[..]))
        );
        assert_eq!(split_last(b"/bin/ls"), Ok((&b"/bin"[..], &b"ls"[..])));
        assert!(split_last(b"/").is_err());
    }

    #[test]
    fn bitmap() {
        let mut b = [0u8; 16];
        set_used(&mut b, 0, true);
        set_used(&mut b, 1, true);
        set_used(&mut b, 9, true);
        assert_eq!(b[0], 0b11);
        assert_eq!(b[1], 0b10);
        assert_eq!(find_free(&b, 0, 128), Some(2));
        set_used(&mut b, 1, false);
        assert_eq!(find_free(&b, 0, 128), Some(1));
        assert_eq!(find_free(&b, 9, 10), None);
    }
}
