//! httpd: a small web server. It listens on port 80 and answers each
//! request for a page with a file from /www, one connection at a time
//! (HTTP/1.0: one request per connection, then close). `httpd -q`
//! serves without printing a line per request.

#![no_std]
#![no_main]

use core::fmt::Write;
use user::{
    Args, Line, SockAddr, accept, bind, close, eprintln, fstat, listen, open,
    println, read, socket, write_all,
};

#[unsafe(no_mangle)]
fn main(args: Args) -> i32 {
    let quiet = args.len() > 1 && args.get(1) == "-q";
    let fd = socket();
    if fd < 0 {
        eprintln!("httpd: socket: error {fd}");
        return 1;
    }
    let fd = fd as usize;
    let any = SockAddr {
        ip: [0; 4], // every address of ours
        port: 80,
    };
    let (b, l) = (bind(fd, any), listen(fd, 4));
    if b < 0 || l < 0 {
        eprintln!("httpd: bind {b}, listen {l}");
        return 1;
    }
    println!("httpd: listening on port 80");
    loop {
        match accept(fd) {
            Ok((conn, peer)) => {
                serve(conn, peer, quiet);
                close(conn);
            }
            Err(e) => eprintln!("httpd: accept: error {e}"),
        }
    }
}

/// Read one request, send one answer.
fn serve(conn: usize, peer: SockAddr, quiet: bool) {
    // The request: lines of text, ending with an empty line.
    let mut req = [0u8; 1024];
    let mut len = 0;
    while len < req.len() && !req[..len].windows(4).any(|w| w == b"\r\n\r\n") {
        let n = read(conn, &mut req[len..]);
        if n <= 0 {
            break;
        }
        len += n as usize;
    }
    // Its first line: "GET /index.html HTTP/1.1".
    let first = req[..len].split(|&b| b == b'\r').next().unwrap_or(b"");
    let first = core::str::from_utf8(first).unwrap_or("");
    let mut words = first.split(' ');
    let (method, path) = (words.next().unwrap_or(""), words.next());
    let path = match path {
        Some("/") => "/index.html",
        Some(p) if p.starts_with('/') && !p.contains("..") => p,
        _ => "",
    };
    let status = if method != "GET" || path.is_empty() {
        answer(conn, "400 Bad Request", b"bad request\n")
    } else {
        send_file(conn, path)
    };
    if !quiet {
        let [a, b, c, d] = peer.ip; // the port changes every time
        let status = status.as_str();
        println!("httpd: {a}.{b}.{c}.{d} {method} {path}: {status}");
    }
}

/// Send /www + `path`, or 404. Returns the status line's number and
/// the body's size, for the log.
fn send_file(conn: usize, path: &str) -> Line {
    let mut name = [0u8; 128];
    let full = b"/www".iter().chain(path.as_bytes());
    let mut n = 0;
    for (slot, &c) in name.iter_mut().zip(full) {
        *slot = c;
        n += 1;
    }
    let Ok(name) = core::ffi::CStr::from_bytes_until_nul(&name[..=n.min(127)])
    else {
        return answer(conn, "404 Not Found", b"not found\n");
    };
    let fd = open(name, 0);
    let size = match fstat(fd as usize) {
        Ok(st) if fd >= 0 && !st.is_dir => st.size,
        _ => {
            if fd >= 0 {
                close(fd as usize);
            }
            return answer(conn, "404 Not Found", b"not found\n");
        }
    };
    let fd = fd as usize;
    let kind = if path.ends_with(".html") {
        "text/html"
    } else {
        "text/plain"
    };
    let mut head = Line::new();
    let _ = write!(
        head,
        "HTTP/1.0 200 OK\r\nContent-Type: {kind}\r\n\
         Content-Length: {size}\r\nConnection: close\r\n\r\n"
    );
    write_all(conn, head.as_bytes());
    let mut buf = [0u8; 4096];
    loop {
        let n = read(fd, &mut buf);
        if n <= 0 || write_all(conn, &buf[..n as usize]) < 0 {
            break;
        }
    }
    close(fd);
    Line::from_fmt(format_args!("200, {size} bytes"))
}

/// A short answer with a message as its body.
fn answer(conn: usize, status: &str, body: &[u8]) -> Line {
    let mut head = Line::new();
    let _ = write!(
        head,
        "HTTP/1.0 {status}\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    write_all(conn, head.as_bytes());
    write_all(conn, body);
    let code = status.split(' ').next().unwrap_or("");
    Line::from_fmt(format_args!("{code}"))
}
