//! ls [DIR]: list a directory (/ if none is given): for each entry,
//! its inode, its size in bytes, and its name, with a / for a
//! directory.

#![no_std]
#![no_main]

use user::{Args, O_DIRECTORY, close, fstat, getdents64, open, println};

#[unsafe(no_mangle)]
fn main(args: Args) -> i32 {
    let dir = if args.len() > 1 { args.get(1) } else { "/" };
    let mut path = Path::new(dir);
    let fd = open(path.c_str(), O_DIRECTORY);
    if fd < 0 {
        println!("ls: {dir}: error {fd}");
        return 1;
    }
    let mut buf = [0u8; 512];
    loop {
        let n = getdents64(fd as usize, &mut buf);
        if n <= 0 {
            break;
        }
        let mut at = 0;
        while at < n as usize {
            let (inode, name, next) = user::next_dirent(&buf, at);
            at = next;
            // Each entry's size: open it and ask.
            path.join(dir, name);
            let f = open(path.c_str(), 0);
            let st = fstat(f as usize);
            close(f as usize);
            match st {
                Ok(st) => {
                    let slash = if st.is_dir { "/" } else { "" };
                    println!("{inode:>4} {:>7}  {name}{slash}", st.size)
                }
                Err(e) => println!("{inode:>4}   error {e}  {name}"),
            }
        }
    }
    close(fd as usize);
    0
}

/// A path built in a fixed buffer, ending in a 0 byte (no heap here).
struct Path {
    buf: [u8; 128],
}

impl Path {
    fn new(s: &str) -> Path {
        let mut p = Path { buf: [0; 128] };
        p.set(&[s]);
        p
    }

    fn set(&mut self, parts: &[&str]) {
        let mut len = 0;
        for part in parts {
            let n = part.len().min(self.buf.len() - 1 - len);
            self.buf[len..len + n].copy_from_slice(&part.as_bytes()[..n]);
            len += n;
        }
        self.buf[len] = 0;
    }

    fn join(&mut self, dir: &str, name: &str) {
        let sep = if dir.ends_with('/') { "" } else { "/" };
        self.set(&[dir, sep, name]);
    }

    fn c_str(&self) -> &core::ffi::CStr {
        core::ffi::CStr::from_bytes_until_nul(&self.buf).unwrap()
    }
}
