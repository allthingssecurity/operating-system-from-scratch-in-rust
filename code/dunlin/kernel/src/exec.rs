//! The loader: from an ELF file to a new address space, ready to run.
//! Each LOAD segment becomes pages at its address with its
//! permissions; then a stack, with the program's arguments on it.
//! Chapter 11: a program that may go anywhere (busybox) goes at BASE,
//! and the stack carries what Linux puts there: the environment and
//! the auxiliary vector.

use crate::frame::FRAME;
use crate::paging::{R, W, X};
use crate::{println, space, trace, user};
use alloc::vec::Vec;
use elf::{DYN, Elf, LOAD, PF_R, PF_W, PF_X, PH_SIZE};

/// The stack: 32 pages (128 KiB) at the top of the program's gigabyte.
/// (Chapter 11: 4 were enough for our programs, not for busybox's sh.)
pub const STACK_TOP: usize = space::END;
pub const STACK_PAGES: usize = 32;

/// At most this many bytes of arguments and environment, with the
/// pointers to them: 8 pages.
const ARGS_MAX: usize = 8 * FRAME;

/// Chapter 11: where a program whose addresses start at 0 (a
/// static-pie, ELF type DYN) goes: the start of the program's gigabyte.
pub const BASE: usize = space::START;

// The auxiliary vector's keys (Linux include/uapi/linux/auxvec.h).
const AT_NULL: usize = 0; // the end of the list
const AT_PHDR: usize = 3; // where the program headers are in memory
const AT_PHENT: usize = 4; // the size of one: 56 bytes
const AT_PHNUM: usize = 5; // how many there are
const AT_PAGESZ: usize = 6; // the page size: 4096
const AT_BASE: usize = 7; // where a dynamic linker went: none, 0
const AT_ENTRY: usize = 9; // the program's first instruction
const AT_RANDOM: usize = 25; // the address of 16 random bytes

/// Why a file could not be loaded.
#[derive(Debug)]
pub enum Error {
    Elf(elf::Error),    // the parser's complaint
    OutsideUser(usize), // segment n is not in the program's gigabyte
    Overlap(usize),     // segment n shares a page with another one
    ArgsTooLong,        // more than ARGS_MAX bytes of arguments
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        match self {
            Error::Elf(e) => write!(f, "not a program we can run: {e:?}"),
            Error::OutsideUser(n) => {
                write!(f, "segment {n} is not in 0x4000_0000..0x8000_0000")
            }
            Error::Overlap(n) => {
                write!(f, "segment {n} shares a page with another")
            }
            Error::ArgsTooLong => {
                write!(f, "more than {ARGS_MAX} bytes of arguments")
            }
        }
    }
}

/// A program, loaded: its page table, first instruction and stack.
/// Chapter 11: and the end of its last segment, where `brk` starts.
pub struct Loaded {
    pub root: usize,
    pub entry: usize,
    pub sp: usize,
    pub end: usize,
}

/// Load the ELF file `bytes` into a new address space, with `args` as
/// its argv and (chapter 11) `env` as its environment. On an error,
/// everything it took is given back.
pub fn load(
    name: &str,
    bytes: &[u8],
    args: &[Vec<u8>],
    env: &[Vec<u8>],
) -> Result<Loaded, Error> {
    let elf = Elf::parse(bytes).map_err(Error::Elf)?;
    let h = &elf.header;
    if trace::on("exec") {
        println!(
            "[trace exec] {name}: {} bytes; type {}, machine {}, entry {:#x}, \
             {} program headers",
            bytes.len(),
            h.kind,
            h.machine,
            h.entry,
            h.phnum
        );
    }
    // Chapter 11: a DYN file's addresses start at 0; add BASE to each.
    let base = if h.kind == DYN { BASE } else { 0 };
    let root = user::new_table();
    let result = map_segments(root, &elf, base).and_then(|end| {
        let aux = auxv(&elf, base);
        Ok((stack(root, args, env, &aux)?, end))
    });
    match result {
        Ok((sp, end)) => Ok(Loaded {
            root,
            entry: base + h.entry as usize,
            sp,
            end,
        }),
        Err(e) => {
            space::free(root);
            Err(e)
        }
    }
}

/// Map every LOAD segment at `base` + its address. Returns the end of
/// the highest one, rounded up to a page.
fn map_segments(root: usize, elf: &Elf, base: usize) -> Result<usize, Error> {
    let mut highest = 0;
    for (n, s) in elf.segments().enumerate() {
        if trace::on("exec") {
            show(&s, base);
        }
        if s.kind != LOAD {
            continue; // notes for other tools: nothing to load
        }
        let start = (s.vaddr as usize).wrapping_add(base);
        let end = start.checked_add(s.memsz as usize);
        let Some(end) =
            end.filter(|&e| start >= space::START && e <= STACK_TOP)
        else {
            return Err(Error::OutsideUser(n));
        };
        let flags = [(PF_R, R), (PF_W, W), (PF_X, X)]
            .iter()
            .filter(|(pf, _)| s.flags & pf != 0)
            .fold(0, |acc, (_, bit)| acc | bit);
        highest = highest.max(end.next_multiple_of(FRAME));
        let data = elf.data(&s);
        for page in (start & !(FRAME - 1)..end).step_by(FRAME) {
            if space::is_mapped(root, page) {
                return Err(Error::Overlap(n));
            }
            let f = space::map_new(root, page, flags);
            // The part of the file's bytes that lands in this page; the
            // rest of the page stays 0 (memsz past filesz: zeros).
            let from = page.max(start);
            let to = (page + FRAME).min(start + data.len());
            if from < to {
                let src = &data[from - start..to - start];
                // SAFETY: `f` is the new frame behind `page`, mapped at
                // its own address; the copy stays inside it.
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        src.as_ptr(),
                        (f + (from - page)) as *mut u8,
                        src.len(),
                    )
                };
            }
        }
    }
    Ok(highest)
}

/// Chapter 11: the facts about the program that Linux hands it on its
/// stack, as (key, value) pairs. musl, the C library busybox is built
/// with, needs AT_PHDR to find its own program headers (and through
/// them, how far it was moved), and AT_RANDOM for 16 random bytes.
fn auxv(elf: &Elf, base: usize) -> Vec<(usize, usize)> {
    let h = &elf.header;
    let mut aux = Vec::new();
    // The program headers are in memory if a LOAD segment covers their
    // place in the file (busybox: yes; our own programs: no).
    let phoff = h.phoff;
    let at = elf.segments().find(|s| {
        s.kind == LOAD && s.offset <= phoff && phoff < s.offset + s.filesz
    });
    if let Some(s) = at {
        let phdr = base + (s.vaddr + (phoff - s.offset)) as usize;
        aux.push((AT_PHDR, phdr));
    }
    aux.push((AT_PHENT, PH_SIZE));
    aux.push((AT_PHNUM, h.phnum as usize));
    aux.push((AT_PAGESZ, FRAME));
    aux.push((AT_BASE, 0)); // no dynamic linker: the program is whole
    aux.push((AT_ENTRY, base + h.entry as usize));
    aux
}

/// Map the stack and put the arguments on it the way Linux does
/// (fs/binfmt_elf.c, create_elf_tables). From the top down: the strings
/// of argv and envp, 16 random bytes; then, from sp up: argc, the argv
/// pointers and a 0, the envp pointers and a 0, the auxiliary vector's
/// pairs ending in (AT_NULL, 0). sp points at argc, a multiple of 16.
fn stack(
    root: usize,
    args: &[Vec<u8>],
    env: &[Vec<u8>],
    aux: &[(usize, usize)],
) -> Result<usize, Error> {
    let strings: usize = args.iter().chain(env).map(|a| a.len() + 1).sum();
    let words = 1 + args.len() + 1 + env.len() + 1 + 2 * (aux.len() + 2);
    if strings + 16 + words * 8 + 16 > ARGS_MAX {
        return Err(Error::ArgsTooLong);
    }
    for i in 1..=STACK_PAGES {
        space::map_new(root, STACK_TOP - i * FRAME, R | W);
    }
    let mut sp = STACK_TOP;
    let mut put = |s: &[u8]| {
        sp -= s.len() + 1; // the string and its 0 byte
        space::write(root, sp, s);
        space::write(root, sp + s.len(), &[0]);
        sp
    };
    let argv: Vec<usize> = args.iter().map(|a| put(a)).collect();
    let envp: Vec<usize> = env.iter().map(|e| put(e)).collect();
    // AT_RANDOM: musl seeds its stack-smashing check from these. The
    // `time` counter is the only changing thing dunlin has: not secret,
    // but different on every run.
    sp = (sp - 16) & !15;
    let random = sp;
    let t = crate::timer::now() as u128 * 0x9e37_79b9_7f4a_7c15;
    space::write(root, random, &t.to_le_bytes());
    let mut words = Vec::new();
    // (The demo-no-auxv feature: chapter 7's stack, with no facts.)
    let aux = if cfg!(feature = "demo-no-auxv") {
        &[]
    } else {
        aux
    };
    words.push(args.len()); // argc
    words.extend(&argv); // argv[0] .. argv[argc - 1]
    words.push(0); // the end of argv
    words.extend(&envp); // the environment, "NAME=value" each
    words.push(0); // the end of envp
    for &(key, value) in aux {
        words.extend([key, value]);
    }
    if !aux.is_empty() {
        words.extend([AT_RANDOM, random]);
    }
    words.extend([AT_NULL, 0]); // the end of the auxiliary vector
    sp = (sp - words.len() * 8) & !15;
    for (i, w) in words.iter().enumerate() {
        space::write(root, sp + i * 8, &w.to_le_bytes());
    }
    Ok(sp)
}

/// One program header, as a trace line.
fn show(s: &elf::Segment, base: usize) {
    if s.kind != LOAD {
        println!("[trace exec]   type {:#x}: not LOAD, skipped", s.kind);
        return;
    }
    let may = |bit, c| if s.flags & bit != 0 { c } else { '-' };
    println!(
        "[trace exec]   LOAD {}{}{} file {:#06x}, {:#06x} bytes -> {:#x}, \
         {:#06x} bytes",
        may(PF_R, 'r'),
        may(PF_W, 'w'),
        may(PF_X, 'x'),
        s.offset,
        s.filesz,
        base + s.vaddr as usize,
        s.memsz
    );
}
