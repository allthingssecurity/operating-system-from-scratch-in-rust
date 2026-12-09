//! Reading an ELF program file: its header and its program headers.
//! Pure logic on a byte slice, so it builds for the kernel and for
//! your computer, where `cargo test` checks it (chapter 7).
//!
//! The field offsets are the ELF64 layout of the System V gABI; the
//! machine number 243 is the RISC-V psABI's `EM_RISCV`.

#![cfg_attr(not(test), no_std)]

/// Program header type 1: "load these bytes into memory".
pub const LOAD: u32 = 1;
/// e_type: 2, a program at fixed addresses; 3 (chapter 11), one that
/// may go anywhere: the loader picks a base and adds it to every
/// address in the file (a static-pie, such as busybox).
pub const EXEC: u16 = 2;
pub const DYN: u16 = 3;
/// The size of one program header in an ELF64 file.
pub const PH_SIZE: usize = 56;
/// Program header flags: may run, may write, may read.
pub const PF_X: u32 = 1;
pub const PF_W: u32 = 2;
pub const PF_R: u32 = 4;

/// What the 64-byte file header says.
#[derive(Debug, PartialEq)]
pub struct Header {
    pub kind: u16,    // e_type: EXEC or (chapter 11) DYN
    pub machine: u16, // e_machine: 243 = RISC-V
    pub entry: u64,   // e_entry: the address of the first instruction
    pub phoff: u64,   // e_phoff: where the program headers start
    pub phnum: u16,   // e_phnum: how many there are
}

/// One program header, 56 bytes in the file.
#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Segment {
    pub kind: u32,   // p_type: LOAD, or something we skip
    pub flags: u32,  // p_flags: PF_R | PF_W | PF_X
    pub offset: u64, // p_offset: where its bytes are in the file
    pub vaddr: u64,  // p_vaddr: where they go in memory
    pub filesz: u64, // p_filesz: how many bytes come from the file
    pub memsz: u64,  // p_memsz: how many in memory (the rest zeros)
}

/// Everything that can be wrong with a file, and where.
#[derive(Debug, PartialEq)]
pub enum Error {
    TooShort,                    // not even a whole 64-byte header
    NotElf,                      // the first 4 bytes are not 7f 'E' 'L' 'F'
    Not64BitLittleEndian,        // byte 4 must be 2, byte 5 must be 1
    NotRiscV(u16),               // e_machine
    NotExecutable(u16),          // e_type
    BadProgramHeaders,           // the table is not where it says
    OutsideFile(usize),          // segment n's bytes run past the end
    FileBiggerThanMemory(usize), // segment n: filesz > memsz
}

/// A parsed file: the header, and the bytes to read segments from.
pub struct Elf<'a> {
    pub header: Header,
    bytes: &'a [u8],
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

impl<'a> Elf<'a> {
    /// Check the header and the program-header table; every later
    /// read stays inside `bytes`.
    pub fn parse(bytes: &'a [u8]) -> Result<Elf<'a>, Error> {
        if bytes.len() < 64 {
            return Err(Error::TooShort);
        }
        if bytes[..4] != *b"\x7fELF" {
            return Err(Error::NotElf);
        }
        if bytes[4] != 2 || bytes[5] != 1 {
            return Err(Error::Not64BitLittleEndian);
        }
        let header = Header {
            kind: u16_at(bytes, 0x10),
            machine: u16_at(bytes, 0x12),
            entry: u64_at(bytes, 0x18),
            phoff: u64_at(bytes, 0x20),
            phnum: u16_at(bytes, 0x38),
        };
        if header.machine != 243 {
            return Err(Error::NotRiscV(header.machine));
        }
        if header.kind != EXEC && header.kind != DYN {
            return Err(Error::NotExecutable(header.kind));
        }
        let table = header.phnum as u64 * PH_SIZE as u64;
        let end = header.phoff.checked_add(table);
        if u16_at(bytes, 0x36) as usize != PH_SIZE
            || end.is_none_or(|end| end > bytes.len() as u64)
        {
            return Err(Error::BadProgramHeaders);
        }
        let elf = Elf { header, bytes };
        for (n, s) in elf.segments().enumerate() {
            let end = s.offset.checked_add(s.filesz);
            if end.is_none_or(|end| end > bytes.len() as u64) {
                return Err(Error::OutsideFile(n));
            }
            // Only a LOAD segment goes into memory. (Chapter 11:
            // busybox's first header, RISC-V attributes, has 0x78 bytes
            // in the file and none in memory, and that is fine.)
            if s.kind == LOAD && s.filesz > s.memsz {
                return Err(Error::FileBiggerThanMemory(n));
            }
        }
        Ok(elf)
    }

    /// Program header `n` (0 to phnum - 1).
    pub fn segment(&self, n: usize) -> Segment {
        let b = &self.bytes[self.header.phoff as usize + n * PH_SIZE..];
        Segment {
            kind: u32_at(b, 0),
            flags: u32_at(b, 4),
            offset: u64_at(b, 8),
            vaddr: u64_at(b, 16),
            filesz: u64_at(b, 32),
            memsz: u64_at(b, 40),
        }
    }

    /// Every program header, in file order.
    pub fn segments(&self) -> impl Iterator<Item = Segment> + '_ {
        (0..self.header.phnum as usize).map(|n| self.segment(n))
    }

    /// The bytes segment `s` brings from the file (parse checked them).
    pub fn data(&self, s: &Segment) -> &'a [u8] {
        &self.bytes[s.offset as usize..(s.offset + s.filesz) as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny valid file: the header and one LOAD segment of 4 bytes
    /// (one instruction) to go at 0x10000, with 8 bytes in memory.
    fn tiny() -> Vec<u8> {
        let mut f = vec![0u8; 64 + 56 + 4];
        f[..6].copy_from_slice(b"\x7fELF\x02\x01");
        f[0x10..0x12].copy_from_slice(&2u16.to_le_bytes());
        f[0x12..0x14].copy_from_slice(&243u16.to_le_bytes());
        f[0x18..0x20].copy_from_slice(&0x10000u64.to_le_bytes());
        f[0x20..0x28].copy_from_slice(&64u64.to_le_bytes());
        f[0x36..0x38].copy_from_slice(&56u16.to_le_bytes());
        f[0x38..0x3a].copy_from_slice(&1u16.to_le_bytes());
        let ph = &mut f[64..120];
        ph[0..4].copy_from_slice(&LOAD.to_le_bytes());
        ph[4..8].copy_from_slice(&(PF_R | PF_X).to_le_bytes());
        ph[8..16].copy_from_slice(&120u64.to_le_bytes());
        ph[16..24].copy_from_slice(&0x10000u64.to_le_bytes());
        ph[32..40].copy_from_slice(&4u64.to_le_bytes());
        ph[40..48].copy_from_slice(&8u64.to_le_bytes());
        f[120..].copy_from_slice(&0x0000_0073u32.to_le_bytes()); // ecall
        f
    }

    #[test]
    fn reads_the_header_and_one_segment() {
        let f = tiny();
        let elf = Elf::parse(&f).unwrap();
        assert_eq!(elf.header.entry, 0x10000);
        let s = elf.segment(0);
        assert_eq!((s.kind, s.vaddr, s.filesz, s.memsz), (LOAD, 0x10000, 4, 8));
        assert_eq!(elf.data(&s), &[0x73, 0, 0, 0]);
    }

    #[test]
    fn rejects_what_is_not_a_riscv_program() {
        assert_eq!(Elf::parse(b"hello").err(), Some(Error::TooShort));
        let mut f = tiny();
        f[1] = b'X';
        assert_eq!(Elf::parse(&f).err(), Some(Error::NotElf));
        let mut f = tiny();
        f[0x12] = 62; // x86-64
        assert_eq!(Elf::parse(&f).err(), Some(Error::NotRiscV(62)));
    }

    #[test]
    fn takes_a_program_that_may_go_anywhere() {
        let mut f = tiny();
        f[0x10] = 3; // DYN, as busybox is
        assert_eq!(Elf::parse(&f).unwrap().header.kind, DYN);
        f[0x10] = 4; // a core dump: not a program
        assert_eq!(Elf::parse(&f).err(), Some(Error::NotExecutable(4)));
    }

    #[test]
    fn rejects_a_segment_past_the_end_of_the_file() {
        let mut f = tiny();
        f[64 + 32..64 + 40].copy_from_slice(&5u64.to_le_bytes());
        assert_eq!(Elf::parse(&f).err(), Some(Error::OutsideFile(0)));
        let mut f = tiny();
        f[0x38] = 200; // 200 program headers in a 124-byte file
        assert_eq!(Elf::parse(&f).err(), Some(Error::BadProgramHeaders));
    }
}
