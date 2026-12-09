//! fetch: get one page from a web server and print it, headers and
//! all. `fetch 10.0.2.2 8000 /hello.txt` connects to 10.0.2.2, port
//! 8000, asks for /hello.txt and copies the answer to standard output
//! until the server closes the connection.

#![no_std]
#![no_main]

use core::fmt::Write;
use user::{
    Args, Line, SockAddr, close, connect, eprintln, read, socket, write,
    write_all,
};

#[unsafe(no_mangle)]
fn main(args: Args) -> i32 {
    if args.len() != 4 {
        eprintln!("usage: fetch ADDRESS PORT PATH");
        return 2;
    }
    let port = args.get(2).parse().unwrap_or(0);
    let Some(server) = SockAddr::parse(args.get(1), port) else {
        eprintln!("fetch: {}: not an IPv4 address", args.get(1));
        return 2;
    };
    let fd = socket();
    if fd < 0 {
        eprintln!("fetch: socket: error {fd}");
        return 1;
    }
    let fd = fd as usize;
    let c = connect(fd, server);
    if c < 0 {
        eprintln!("fetch: connect to {server}: error {c}");
        return 1;
    }
    let mut req = Line::new();
    let _ = write!(
        req,
        "GET {} HTTP/1.0\r\nHost: {}\r\n\r\n",
        args.get(3),
        args.get(1)
    );
    write_all(fd, req.as_bytes());
    // The answer: everything until the server closes (read gives 0).
    let mut buf = [0u8; 4096];
    let mut total = 0;
    loop {
        let n = read(fd, &mut buf);
        if n <= 0 {
            break;
        }
        write(1, &buf[..n as usize]);
        total += n;
    }
    close(fd);
    eprintln!("fetch: {total} bytes from {server}");
    0
}
