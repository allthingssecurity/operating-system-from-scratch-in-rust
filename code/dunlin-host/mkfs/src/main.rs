//! mkfs: make a disk image with dunlin's filesystem on it, holding a
//! copy of a folder on your computer.
//!
//!   mkfs IMAGE FOLDER [MIB]
//!
//! IMAGE is overwritten. Every file and folder under FOLDER goes on the
//! disk with the same path ("FOLDER/bin/ls" becomes "/bin/ls"), in name
//! order, so the same folder always gives the same image. Chapter 11:
//! hard links stay hard links: names that are one file on your
//! computer are one inode on the disk, with that many links.

use fs::{BLOCK, DIR, DIRENT_SIZE, FILE, Inode, ROOT, Superblock};
use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::{env, process};

const INODES: u32 = 128;

/// The disk while we build it: all of it in memory, written out once.
struct Disk {
    bytes: Vec<u8>,
    sb: Superblock,
    next_inode: u32,
    // Chapter 11: the file on your computer (device, inode) -> its
    // inode on the disk, and how many names it has there so far.
    seen: HashMap<(u64, u64), (u32, u16)>,
}

impl Disk {
    fn new(blocks: u32) -> Disk {
        let sb = Superblock::new(blocks, INODES);
        let mut disk = Disk {
            bytes: vec![0; blocks as usize * BLOCK],
            sb,
            next_inode: ROOT,
            seen: HashMap::new(),
        };
        sb.write(disk.block(0));
        // The superblock, the bitmap and the inodes are in use.
        for n in 0..sb.data_start {
            disk.set_used(n);
        }
        disk
    }

    fn block(&mut self, n: u32) -> &mut [u8] {
        let at = n as usize * BLOCK;
        &mut self.bytes[at..at + BLOCK]
    }

    fn set_used(&mut self, n: u32) {
        let bitmap = self.sb.bitmap;
        fs::set_used(self.block(bitmap), n as usize, true);
    }

    fn alloc_block(&mut self) -> u32 {
        let (from, to) = (self.sb.data_start as usize, self.sb.blocks as usize);
        let bitmap = self.sb.bitmap;
        let n = fs::find_free(self.block(bitmap), from, to)
            .unwrap_or_else(|| fail("the disk is full")) as u32;
        self.set_used(n);
        n
    }

    fn alloc_inode(&mut self) -> u32 {
        let n = self.next_inode;
        if n >= self.sb.inodes {
            fail("no inodes left");
        }
        self.next_inode += 1;
        n
    }

    fn put_inode(&mut self, n: u32, inode: &Inode) {
        let (block, at) = self.sb.inode_at(n);
        inode.write(&mut self.block(block)[at..]);
    }

    /// Fill inode `n` with `kind` and `data`; returns how many blocks
    /// that took (with the indirect block, if any).
    fn fill(&mut self, n: u32, kind: u16, data: &[u8]) -> usize {
        if data.len() > fs::MAX_FILE {
            fail("a file is larger than 4 MiB");
        }
        let mut inode = Inode {
            kind,
            links: 1,
            size: data.len() as u32,
            ..Default::default()
        };
        let mut used = 0;
        for (i, chunk) in data.chunks(BLOCK).enumerate() {
            let b = self.alloc_block();
            self.block(b)[..chunk.len()].copy_from_slice(chunk);
            used += 1;
            match fs::slot(i) {
                fs::Slot::Direct(d) => inode.direct[d] = b,
                fs::Slot::Indirect(j) => {
                    if inode.indirect == 0 {
                        inode.indirect = self.alloc_block();
                        used += 1;
                    }
                    let ind = inode.indirect;
                    fs::set_indirect_entry(self.block(ind), j, b);
                }
                fs::Slot::TooFar => unreachable!(),
            }
        }
        self.put_inode(n, &inode);
        used
    }

    /// Copy the folder `dir` onto the disk as a directory; returns its
    /// inode. `shown` is its path on the disk, for the listing.
    fn add_dir(&mut self, dir: &Path, shown: &str) -> u32 {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .unwrap_or_else(|e| fail(&format!("{}: {e}", dir.display())))
            .map(|e| e.unwrap().file_name())
            .collect();
        names.sort();
        // Reserve the directory's inode first, so a parent's number is
        // lower than its children's.
        let me = self.alloc_inode();
        println!("{shown:<16} inode {me:>3}  directory");
        let mut entries = Vec::new();
        for name in names {
            let name_s = name.to_string_lossy().into_owned();
            let path = dir.join(&name);
            let on_disk = format!("{}/{name_s}", shown.trim_end_matches('/'));
            let meta = std::fs::metadata(&path).unwrap();
            let key = (meta.dev(), meta.ino());
            let inode = if path.is_dir() {
                self.add_dir(&path, &on_disk)
            } else if let Some((n, links)) = self.seen.get_mut(&key) {
                // A second name for a file we already copied.
                *links += 1;
                let n = *n;
                if *links <= 3 {
                    println!("{on_disk:<16} inode {n:>3}  a hard link");
                }
                n
            } else {
                let data = std::fs::read(&path).unwrap();
                let n = self.alloc_inode();
                let blocks = self.fill(n, FILE, &data);
                println!(
                    "{on_disk:<16} inode {n:>3}  file, {} bytes, {blocks} \
                     block{}",
                    data.len(),
                    if blocks == 1 { "" } else { "s" }
                );
                if meta.nlink() > 1 {
                    self.seen.insert(key, (n, 1));
                }
                n
            };
            let mut e = [0u8; DIRENT_SIZE];
            fs::write_dirent(&mut e, inode, name_s.as_bytes())
                .unwrap_or_else(|_| fail(&format!("bad name {name_s:?}")));
            entries.extend_from_slice(&e);
        }
        // The directory's contents: its entries, as a file.
        self.fill(me, DIR, &entries);
        me
    }

    /// Write each hard-linked file's count of names into its inode.
    fn set_links(&mut self) {
        let all: Vec<(u32, u16)> = self.seen.values().copied().collect();
        for (n, links) in all {
            let (block, at) = self.sb.inode_at(n);
            let mut inode = Inode::read(&self.block(block)[at..]);
            inode.links = links;
            self.put_inode(n, &inode);
            if links > 3 {
                println!("(and {} more hard links to inode {n})", links - 3);
            }
        }
    }
}

fn fail(why: &str) -> ! {
    eprintln!("mkfs: {why}");
    process::exit(1)
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 3 || args.len() > 4 {
        fail("usage: mkfs IMAGE FOLDER [MIB]");
    }
    let mib: u32 = args.get(3).map_or(8, |m| m.parse().unwrap_or(0));
    if !(1..=128).contains(&mib) {
        fail("the size must be 1 to 128 MiB");
    }
    let blocks = mib * 1024 * 1024 / BLOCK as u32;
    let mut disk = Disk::new(blocks);
    let sb = disk.sb;
    println!(
        "mkfs: {}: {mib} MiB, {blocks} blocks of {BLOCK} bytes",
        args[1]
    );
    println!(
        "mkfs: block 0 superblock, block {} bitmap, blocks {}-{} inodes \
         ({INODES}), blocks {}-{} data",
        sb.bitmap,
        sb.inode_start,
        sb.data_start - 1,
        sb.data_start,
        blocks - 1
    );
    let root = disk.add_dir(Path::new(&args[2]), "/");
    assert_eq!(root, ROOT);
    disk.set_links();
    let bitmap = disk.sb.bitmap;
    let used = (0..blocks as usize)
        .filter(|&n| fs::is_used(disk.block(bitmap), n))
        .count();
    println!(
        "mkfs: {} inodes and {used} blocks used, {} blocks free",
        disk.next_inode - 1,
        blocks as usize - used
    );
    std::fs::write(&args[1], &disk.bytes)
        .unwrap_or_else(|e| fail(&format!("{}: {e}", args[1])));
}
