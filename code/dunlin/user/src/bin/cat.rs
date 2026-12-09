//! cat: copy each file named, or standard input if none, to standard
//! output.

#![no_std]
#![no_main]

use user::{Args, close, eprintln, open, read, write};

fn copy(fd: usize) -> Result<(), isize> {
    let mut buf = [0u8; 4096];
    loop {
        let n = read(fd, &mut buf);
        if n < 0 {
            return Err(n);
        }
        if n == 0 {
            return Ok(()); // the end
        }
        let w = write(1, &buf[..n as usize]);
        if w < 0 {
            return Err(w);
        }
    }
}

#[unsafe(no_mangle)]
fn main(args: Args) -> i32 {
    if args.len() == 1 {
        return copy(0).map_or(1, |()| 0);
    }
    let mut code = 0;
    for i in 1..args.len() {
        let fd = open(args.get_c(i), 0);
        if fd < 0 {
            eprintln!("cat: {}: error {fd}", args.get(i));
            code = 1;
            continue;
        }
        if let Err(e) = copy(fd as usize) {
            eprintln!("cat: {}: error {e}", args.get(i));
            code = 1;
        }
        close(fd as usize);
    }
    code
}
