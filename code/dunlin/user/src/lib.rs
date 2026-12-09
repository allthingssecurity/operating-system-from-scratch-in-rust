//! The user library: the little every dunlin program links with.
//! System calls with Linux's numbers for riscv64, `print!` on top of
//! `write`, and the first instructions, which find argc and argv on
//! the stack the kernel built.

#![no_std]

use core::arch::{asm, global_asm};
use core::ffi::{CStr, c_char};
use core::fmt::{self, Write};

// The numbers Linux gives these calls on riscv64
// (include/uapi/asm-generic/unistd.h).
const DUP3: usize = 24;
const OPENAT: usize = 56;
const CLOSE: usize = 57;
const GETDENTS64: usize = 61;
const PIPE2: usize = 59;
const LSEEK: usize = 62;
const READ: usize = 63;
const WRITE: usize = 64;
const FSTAT: usize = 80;
const EXIT: usize = 93;
const GETPID: usize = 172;
const GETPPID: usize = 173;
const CLONE: usize = 220;
const EXECVE: usize = 221;
const WAIT4: usize = 260;

/// One system call: the number in a7, arguments in a0 to a3, the
/// answer back in a0 (a negative number is an error).
fn syscall(n: usize, args: [usize; 4]) -> isize {
    let ret: isize;
    // SAFETY: ecall traps into dunlin, which reads a7 and a0..a3,
    // writes a0 and changes nothing else of ours.
    unsafe {
        asm!("ecall", in("a7") n, inlateout("a0") args[0] => ret,
             in("a1") args[1], in("a2") args[2], in("a3") args[3]);
    }
    ret
}

pub fn write(fd: usize, bytes: &[u8]) -> isize {
    syscall(WRITE, [fd, bytes.as_ptr() as usize, bytes.len(), 0])
}

// Chapter 8: files. openat's flags, as Linux numbers them.
pub const O_RDONLY: usize = 0;
pub const O_WRONLY: usize = 1;
pub const O_RDWR: usize = 2;
pub const O_CREAT: usize = 0o100;
pub const O_TRUNC: usize = 0o1000;
pub const O_APPEND: usize = 0o2000;
pub const O_DIRECTORY: usize = 0o200000;
const AT_FDCWD: isize = -100;

/// Open the file at `path`: its number (3 or more), or an error.
pub fn open(path: &CStr, flags: usize) -> isize {
    let path = path.as_ptr() as usize;
    syscall(OPENAT, [AT_FDCWD as usize, path, flags, 0o644])
}

pub fn close(fd: usize) -> isize {
    syscall(CLOSE, [fd, 0, 0, 0])
}

/// Read up to `buf.len()` bytes: how many came (0 at the end).
pub fn read(fd: usize, buf: &mut [u8]) -> isize {
    syscall(READ, [fd, buf.as_mut_ptr() as usize, buf.len(), 0])
}

/// Chapter 9: make `new` stand for what `old` stands for.
pub fn dup3(old: usize, new: usize) -> isize {
    syscall(DUP3, [old, new, 0, 0])
}

/// Chapter 9: a new pipe: Ok((its read end, its write end)).
pub fn pipe() -> Result<(usize, usize), isize> {
    let mut fds = [0i32; 2];
    let r = syscall(PIPE2, [fds.as_mut_ptr() as usize, 0, 0, 0]);
    if r < 0 {
        return Err(r);
    }
    Ok((fds[0] as usize, fds[1] as usize))
}

/// Move the file's offset; whence 0 = from the start, 2 = the end.
pub fn lseek(fd: usize, offset: isize, whence: usize) -> isize {
    syscall(LSEEK, [fd, offset as usize, whence, 0])
}

/// What fstat tells us (a few fields of Linux's struct stat).
pub struct Stat {
    pub inode: u64,
    pub is_dir: bool,
    pub size: u64,
}

pub fn fstat(fd: usize) -> Result<Stat, isize> {
    let mut st = [0u64; 16]; // 128 bytes
    let r = syscall(FSTAT, [fd, st.as_mut_ptr() as usize, 0, 0]);
    if r < 0 {
        return Err(r);
    }
    Ok(Stat {
        inode: st[1],
        is_dir: (st[2] as u32) & 0o170000 == 0o040000, // st_mode
        size: st[6],
    })
}

/// Directory entries, packed into `buf` as Linux's linux_dirent64:
/// how many bytes were filled (0 at the end).
pub fn getdents64(fd: usize, buf: &mut [u8]) -> isize {
    syscall(GETDENTS64, [fd, buf.as_mut_ptr() as usize, buf.len(), 0])
}

/// One entry from a getdents64 buffer, and where the next one starts.
pub fn next_dirent(buf: &[u8], at: usize) -> (u64, &str, usize) {
    let word = |i: usize| u64::from_le_bytes(buf[i..i + 8].try_into().unwrap());
    let reclen = u16::from_le_bytes([buf[at + 16], buf[at + 17]]) as usize;
    let name = &buf[at + 19..at + reclen];
    let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    let name = core::str::from_utf8(&name[..len]).unwrap_or("?");
    (word(at), name, at + reclen)
}

pub fn exit(code: i32) -> ! {
    syscall(EXIT, [code as usize, 0, 0, 0]);
    unreachable!("exit returned");
}

pub fn getpid() -> isize {
    syscall(GETPID, [0; 4])
}

pub fn getppid() -> isize {
    syscall(GETPPID, [0; 4])
}

/// Linux's fork on riscv64: clone with flags 17, "tell the parent
/// when this child ends", and nothing else. Returns 0 in the child and
/// the child's id in the parent.
pub fn fork() -> isize {
    syscall(CLONE, [17, 0, 0, 0])
}

/// Replace this program with `path`, giving it `args` as argv. Only
/// returns if that failed.
pub fn exec(path: &CStr, args: &[&CStr]) -> isize {
    exec_env(path, args, &[]) // no environment
}

/// Chapter 11: exec with an environment, `NAME=value` strings.
pub fn exec_env(path: &CStr, args: &[&CStr], env: &[&CStr]) -> isize {
    let mut argv = [core::ptr::null::<c_char>(); 16];
    for (slot, arg) in argv.iter_mut().zip(args.iter().take(15)) {
        *slot = arg.as_ptr(); // the last slot stays null: the end
    }
    let mut envp = [core::ptr::null::<c_char>(); 8];
    for (slot, e) in envp.iter_mut().zip(env.iter().take(7)) {
        *slot = e.as_ptr();
    }
    let path = path.as_ptr() as usize;
    syscall(
        EXECVE,
        [path, argv.as_ptr() as usize, envp.as_ptr() as usize, 0],
    )
}

/// Wait for any child to end: Ok((its id, its exit code)).
pub fn wait() -> Result<(isize, i32), isize> {
    let mut status = 0i32;
    let pid =
        syscall(WAIT4, [-1isize as usize, &raw mut status as usize, 0, 0]);
    if pid < 0 {
        return Err(pid);
    }
    Ok((pid, status >> 8 & 0xff)) // Linux keeps the code in byte 1
}

/// The `time` CSR, 10 million counts a second (dunlin lets user mode
/// read it).
pub fn time() -> u64 {
    let t: u64;
    // SAFETY: rdtime only reads a counter.
    unsafe { asm!("rdtime {}", out(reg) t) };
    t
}

/// A program's arguments, as the kernel left them on the stack.
pub struct Args {
    argc: usize,
    argv: *const *const c_char,
}

impl Args {
    pub fn len(&self) -> usize {
        self.argc
    }

    pub fn is_empty(&self) -> bool {
        self.argc == 0
    }

    /// Argument `i` as the C string it is on the stack.
    pub fn get_c(&self, i: usize) -> &'static CStr {
        assert!(i < self.argc);
        // SAFETY: as in `get`.
        unsafe { CStr::from_ptr(*self.argv.add(i)) }
    }

    /// Argument `i` (0 is the program's name), or "" if it is not text.
    pub fn get(&self, i: usize) -> &'static str {
        assert!(i < self.argc);
        // SAFETY: the kernel put argc pointers to strings that end in
        // 0 on our stack, which stays for the life of the program.
        let s = unsafe { CStr::from_ptr(*self.argv.add(i)) };
        s.to_str().unwrap_or("")
    }
}

// The first instructions: the kernel starts us with sp pointing at
// argc, then the argv pointers. Pass sp to `start` as its argument.
global_asm!(
    ".section .text.entry",
    ".globl _start",
    "_start:",
    "    mv a0, sp", // start(sp)
    "    call start",
);

unsafe extern "Rust" {
    /// Each program's own `main`.
    fn main(args: Args) -> i32;
}

#[unsafe(no_mangle)]
extern "C" fn start(sp: *const usize) -> ! {
    // SAFETY: the kernel built this stack: argc, then argv[0..argc].
    let args = unsafe {
        Args {
            argc: *sp,
            argv: sp.add(1) as *const *const c_char,
        }
    };
    // SAFETY: every program defines `main` with this signature.
    exit(unsafe { main(args) })
}

/// One line at a time: format into a buffer, then one `write`, so two
/// programs' lines never mix.
pub struct Line {
    buf: [u8; 200],
    len: usize,
}

impl Line {
    pub fn new() -> Line {
        Line {
            buf: [0; 200],
            len: 0,
        }
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.buf[..self.len]
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(self.as_bytes()).unwrap_or("?")
    }
}

impl Default for Line {
    fn default() -> Self {
        Line::new()
    }
}

impl Write for Line {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let n = s.len().min(self.buf.len() - self.len);
        self.buf[self.len..self.len + n].copy_from_slice(&s.as_bytes()[..n]);
        self.len += n;
        Ok(())
    }
}

/// Format one line and write it to `fd` (chapter 9: 1 or 2).
pub fn _print(fd: usize, args: fmt::Arguments) {
    let mut line = Line::new();
    let _ = line.write_fmt(args);
    write(fd, &line.buf[..line.len]);
}

#[macro_export]
macro_rules! print {
    ($($arg:tt)*) => { $crate::_print(1, format_args!($($arg)*)) };
}

/// Chapter 9: to descriptor 2, standard error.
#[macro_export]
macro_rules! eprintln {
    ($($arg:tt)*) => {
        $crate::_print(2, format_args!("{}\n", format_args!($($arg)*)))
    };
}

/// Chapter 9: read a descriptor a line at a time, through a buffer,
/// so that a program makes one `read` per buffer, not per byte.
pub struct Lines {
    fd: usize,
    buf: [u8; 512],
    start: usize,
    end: usize,
}

impl Lines {
    pub fn new(fd: usize) -> Lines {
        Lines {
            fd,
            buf: [0; 512],
            start: 0,
            end: 0,
        }
    }

    /// The next line, without its '\n', copied into `out` (cut short
    /// if it is longer). None at the end of the input.
    pub fn next<'a>(&mut self, out: &'a mut [u8]) -> Option<&'a [u8]> {
        let mut len = 0;
        loop {
            if self.start == self.end {
                let n = read(self.fd, &mut self.buf);
                if n <= 0 {
                    // The end: a last line without '\n' still counts.
                    return (len > 0).then_some(&out[..len]);
                }
                (self.start, self.end) = (0, n as usize);
            }
            let byte = self.buf[self.start];
            self.start += 1;
            if byte == b'\n' {
                return Some(&out[..len]);
            }
            if len < out.len() {
                out[len] = byte;
                len += 1;
            }
        }
    }
}

// Chapter 10: sockets, with Linux's numbers on riscv64.
const SOCKET: usize = 198;
const BIND: usize = 200;
const LISTEN: usize = 201;
const ACCEPT: usize = 202;
const CONNECT: usize = 203;
const AF_INET: usize = 2; // IPv4
const SOCK_STREAM: usize = 1; // TCP

/// An IPv4 address and a port: 10.0.2.2:8000.
#[derive(Clone, Copy)]
pub struct SockAddr {
    pub ip: [u8; 4],
    pub port: u16,
}

impl SockAddr {
    /// Linux's struct sockaddr_in: the family, the port (most
    /// significant byte first), the address, 8 zero bytes.
    fn to_bytes(self) -> [u8; 16] {
        let mut b = [0u8; 16];
        b[0..2].copy_from_slice(&(AF_INET as u16).to_le_bytes());
        b[2..4].copy_from_slice(&self.port.to_be_bytes());
        b[4..8].copy_from_slice(&self.ip);
        b
    }

    /// "10.0.2.2" and a port; None if the address is not four numbers.
    pub fn parse(ip: &str, port: u16) -> Option<SockAddr> {
        let mut out = [0u8; 4];
        let mut parts = ip.split('.');
        for byte in &mut out {
            *byte = parts.next()?.parse().ok()?;
        }
        parts.next().is_none().then_some(SockAddr { ip: out, port })
    }
}

impl fmt::Display for SockAddr {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let [a, b, c, d] = self.ip;
        write!(f, "{a}.{b}.{c}.{d}:{}", self.port)
    }
}

/// A new TCP socket: its file descriptor.
pub fn socket() -> isize {
    syscall(SOCKET, [AF_INET, SOCK_STREAM, 0, 0])
}

pub fn bind(fd: usize, addr: SockAddr) -> isize {
    let b = addr.to_bytes();
    syscall(BIND, [fd, b.as_ptr() as usize, b.len(), 0])
}

pub fn listen(fd: usize, backlog: usize) -> isize {
    syscall(LISTEN, [fd, backlog, 0, 0])
}

/// Wait for a connection: its descriptor, and who it is from.
pub fn accept(fd: usize) -> Result<(usize, SockAddr), isize> {
    let mut b = [0u8; 16];
    let mut len = 16u32;
    let r = syscall(
        ACCEPT,
        [fd, b.as_mut_ptr() as usize, &raw mut len as usize, 0],
    );
    if r < 0 {
        return Err(r);
    }
    let addr = SockAddr {
        ip: [b[4], b[5], b[6], b[7]],
        port: u16::from_be_bytes([b[2], b[3]]),
    };
    Ok((r as usize, addr))
}

pub fn connect(fd: usize, addr: SockAddr) -> isize {
    let b = addr.to_bytes();
    syscall(CONNECT, [fd, b.as_ptr() as usize, b.len(), 0])
}

/// Write all of `bytes`, however many calls it takes.
pub fn write_all(fd: usize, mut bytes: &[u8]) -> isize {
    while !bytes.is_empty() {
        let n = write(fd, bytes);
        if n <= 0 {
            return n;
        }
        bytes = &bytes[n as usize..];
    }
    0
}

impl Line {
    /// A line with `args` formatted into it.
    pub fn from_fmt(args: fmt::Arguments) -> Line {
        let mut line = Line::new();
        let _ = line.write_fmt(args);
        line
    }
}

#[macro_export]
macro_rules! println {
    ($($arg:tt)*) => { $crate::print!("{}\n", format_args!($($arg)*)) };
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    println!("panic in pid {}: {}", getpid(), info.message());
    exit(101)
}
