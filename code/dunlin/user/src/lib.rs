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
const WRITE: usize = 64;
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
    let mut argv = [core::ptr::null::<c_char>(); 16];
    for (slot, arg) in argv.iter_mut().zip(args.iter().take(15)) {
        *slot = arg.as_ptr(); // the last slot stays null: the end
    }
    let envp = [core::ptr::null::<c_char>()]; // no environment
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

impl Write for Line {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let n = s.len().min(self.buf.len() - self.len);
        self.buf[self.len..self.len + n].copy_from_slice(&s.as_bytes()[..n]);
        self.len += n;
        Ok(())
    }
}

pub fn _print(args: fmt::Arguments) {
    let mut line = Line {
        buf: [0; 200],
        len: 0,
    };
    let _ = line.write_fmt(args);
    write(1, &line.buf[..line.len]);
}

#[macro_export]
macro_rules! print {
    ($($arg:tt)*) => { $crate::_print(format_args!($($arg)*)) };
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
