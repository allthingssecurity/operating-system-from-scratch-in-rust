//! cat FILE...: copy each file to the console.

#![no_std]
#![no_main]

use user::{Args, close, open, println, read, write};

#[unsafe(no_mangle)]
fn main(args: Args) -> i32 {
    for i in 1..args.len() {
        let mut path = [0u8; 128];
        let name = args.get(i);
        let n = name.len().min(127);
        path[..n].copy_from_slice(&name.as_bytes()[..n]);
        let path = core::ffi::CStr::from_bytes_until_nul(&path).unwrap();
        let fd = open(path, 0);
        if fd < 0 {
            println!("cat: {name}: error {fd}");
            return 1;
        }
        let mut buf = [0u8; 512];
        loop {
            let n = read(fd as usize, &mut buf);
            if n <= 0 {
                break;
            }
            write(1, &buf[..n as usize]);
        }
        close(fd as usize);
    }
    0
}
