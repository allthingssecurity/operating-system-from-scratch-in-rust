//! The loader: from an ELF file to a new address space, ready to run.
//! Each LOAD segment becomes pages at its address with its
//! permissions; then a stack, with the program's arguments on it.

use crate::frame::FRAME;
use crate::paging::{R, W, X};
use crate::{println, space, trace, user};
use alloc::vec::Vec;
use elf::{Elf, LOAD, PF_R, PF_W, PF_X};

/// The stack: 4 pages at the top of the program's gigabyte.
pub const STACK_TOP: usize = space::END;
const STACK_PAGES: usize = 4;

/// At most this many bytes of arguments (one page, with the pointers).
const ARGS_MAX: usize = FRAME;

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
pub struct Loaded {
    pub root: usize,
    pub entry: usize,
    pub sp: usize,
}

/// Load the ELF file `bytes` into a new address space, with `args` as
/// its argv. On an error, everything it took is given back.
pub fn load(
    name: &str,
    bytes: &[u8],
    args: &[Vec<u8>],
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
    let root = user::new_table();
    let result = map_segments(root, &elf).and_then(|()| stack(root, args));
    match result {
        Ok(sp) => Ok(Loaded {
            root,
            entry: h.entry as usize,
            sp,
        }),
        Err(e) => {
            space::free(root);
            Err(e)
        }
    }
}

fn map_segments(root: usize, elf: &Elf) -> Result<(), Error> {
    for (n, s) in elf.segments().enumerate() {
        if trace::on("exec") {
            show(&s);
        }
        if s.kind != LOAD {
            continue; // notes for other tools: nothing to load
        }
        let start = s.vaddr as usize;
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
    Ok(())
}

/// Map the stack and put the arguments on it the way Linux does: the
/// strings at the top; below them argc, the argv pointers, a 0, then an
/// empty environment list (a 0) and an empty list of facts about the
/// machine (a pair of 0s). sp points at argc, a multiple of 16.
fn stack(root: usize, args: &[Vec<u8>]) -> Result<usize, Error> {
    let size: usize = args.iter().map(|a| a.len() + 1 + 8).sum();
    if size + 6 * 8 > ARGS_MAX {
        return Err(Error::ArgsTooLong);
    }
    for i in 1..=STACK_PAGES {
        space::map_new(root, STACK_TOP - i * FRAME, R | W);
    }
    let mut sp = STACK_TOP;
    let mut argv = Vec::new();
    for arg in args {
        sp -= arg.len() + 1; // the string and its 0 byte
        space::write(root, sp, arg);
        space::write(root, sp + arg.len(), &[0]);
        argv.push(sp);
    }
    let mut words = Vec::new();
    words.push(args.len()); // argc
    words.extend(&argv); // argv[0] .. argv[argc - 1]
    words.extend([0, 0, 0, 0]); // end of argv; envp; the facts' end
    sp = (sp - words.len() * 8) & !15;
    for (i, w) in words.iter().enumerate() {
        space::write(root, sp + i * 8, &w.to_le_bytes());
    }
    Ok(sp)
}

/// One program header, as a trace line.
fn show(s: &elf::Segment) {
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
        s.vaddr,
        s.memsz
    );
}
