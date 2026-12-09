//! The socket system calls, with Linux's numbers and meanings on
//! riscv64. A socket is one more kind of open file (fd.rs): `socket`
//! puts one in the descriptor table, and read, write and close work on
//! it as on a pipe. The work itself is in net.rs.

use crate::fd::File;
use crate::net::{self, Error};
use crate::{process, sched, space};
use alloc::sync::Arc;
use smoltcp::wire::Ipv4Address;

pub const SOCKET: usize = 198;
pub const BIND: usize = 200;
pub const LISTEN: usize = 201;
pub const ACCEPT: usize = 202;
pub const CONNECT: usize = 203;
pub const SENDTO: usize = 206;
pub const RECVFROM: usize = 207;
pub const SETSOCKOPT: usize = 208;
pub const SHUTDOWN: usize = 210;
pub const ACCEPT4: usize = 242;

// Linux include/linux/socket.h, include/uapi/linux/in.h.
const AF_INET: usize = 2; // IPv4
const SOCK_STREAM: usize = 1; // a TCP byte stream
const SOCK_TYPE: usize = 0xf; // the type's bits; the rest are flags
const SOL_SOCKET: usize = 1;
const SO_REUSEADDR: usize = 2;
const IPPROTO_TCP: usize = 6;
const TCP_NODELAY: usize = 1;

// Errors, with Linux's numbers.
const EBADF: isize = -9;
const EFAULT: isize = -14;
const EINVAL: isize = -22;
const EMFILE: isize = -24;
const EPIPE: isize = -32;
const ENOPROTOOPT: isize = -92;
const EPROTONOSUPPORT: isize = -93;
const ENOTSOCK: isize = -88;
const EAFNOSUPPORT: isize = -97;
const EADDRINUSE: isize = -98;
const ECONNREFUSED: isize = -111;

fn errno(e: Error) -> isize {
    match e {
        Error::BadState => EINVAL,
        Error::InUse => EADDRINUSE,
        Error::Refused => ECONNREFUSED,
        Error::Closed => EPIPE,
    }
}

fn root() -> usize {
    sched::task(sched::current()).1
}

/// The socket number behind descriptor `fd`.
fn sock(fd: usize) -> Result<usize, isize> {
    match process::file(fd).as_deref() {
        Some(File::Socket(id)) => Ok(*id),
        Some(_) => Err(ENOTSOCK),
        None => Err(EBADF),
    }
}

/// socket(domain, type, protocol): IPv4 and TCP are all we have.
pub fn socket(domain: usize, kind: usize) -> isize {
    if domain != AF_INET {
        return EAFNOSUPPORT;
    }
    if kind & SOCK_TYPE != SOCK_STREAM {
        return EPROTONOSUPPORT;
    }
    let file = Arc::new(File::Socket(net::socket()));
    match process::install(file) {
        Some(fd) => fd as isize,
        None => EMFILE, // dropping `file` closed the socket again
    }
}

/// A `struct sockaddr_in` (16 bytes): the family (2, in the machine's
/// byte order), the port and the address (both most significant byte
/// first, "network order"), then 8 zero bytes.
fn read_addr(addr: usize, len: usize) -> Result<(Ipv4Address, u16), isize> {
    if len < 16 {
        return Err(EINVAL);
    }
    let b = space::read_user(root(), addr, 16).map_err(|_| EFAULT)?;
    if u16::from_le_bytes([b[0], b[1]]) as usize != AF_INET {
        return Err(EAFNOSUPPORT);
    }
    let port = u16::from_be_bytes([b[2], b[3]]);
    Ok((Ipv4Address::new(b[4], b[5], b[6], b[7]), port))
}

fn write_addr(addr: usize, len: usize, ip: Ipv4Address, port: u16) -> isize {
    if addr == 0 {
        return 0; // the caller does not want to know
    }
    let mut b = [0u8; 16];
    b[0..2].copy_from_slice(&(AF_INET as u16).to_le_bytes());
    b[2..4].copy_from_slice(&port.to_be_bytes());
    b[4..8].copy_from_slice(&ip.octets());
    let ok = space::write_user(root(), addr, &b).is_ok()
        && (len == 0
            || space::write_user(root(), len, &16u32.to_le_bytes()).is_ok());
    if ok { 0 } else { EFAULT }
}

/// bind(fd, addr, len): use this port. Any address is ours.
pub fn bind(fd: usize, addr: usize, len: usize) -> isize {
    let id = match sock(fd) {
        Ok(id) => id,
        Err(e) => return e,
    };
    match read_addr(addr, len) {
        Ok((_, port)) => net::bind(id, port).map_or_else(errno, |()| 0),
        Err(e) => e,
    }
}

pub fn listen(fd: usize, backlog: usize) -> isize {
    match sock(fd) {
        Ok(id) => net::listen(id, backlog).map_or_else(errno, |()| 0),
        Err(e) => e,
    }
}

/// accept(fd, addr, len): sleep until a connection arrives on the
/// listening socket `fd`; a new descriptor for it, and who it is from
/// in `addr`. accept4's flags are not needed by our programs.
pub fn accept(fd: usize, addr: usize, len: usize) -> isize {
    let id = match sock(fd) {
        Ok(id) => id,
        Err(e) => return e,
    };
    let (new, ip, port) = match net::accept(id) {
        Ok(a) => a,
        Err(e) => return errno(e),
    };
    let Some(newfd) = process::install(Arc::new(File::Socket(new))) else {
        return EMFILE;
    };
    let e = write_addr(addr, len, ip, port);
    if e < 0 { e } else { newfd as isize }
}

/// connect(fd, addr, len): open a connection; sleep until it is up.
pub fn connect(fd: usize, addr: usize, len: usize) -> isize {
    let id = match sock(fd) {
        Ok(id) => id,
        Err(e) => return e,
    };
    match read_addr(addr, len) {
        Ok((ip, port)) => net::connect(id, ip, port).map_or_else(errno, |()| 0),
        Err(e) => e,
    }
}

/// setsockopt: the two options web programs set; both change nothing
/// for us (smoltcp lets a port be reused at once, and sends each write
/// as soon as it can).
pub fn setsockopt(fd: usize, level: usize, name: usize) -> isize {
    if let Err(e) = sock(fd) {
        return e;
    }
    match (level, name) {
        (SOL_SOCKET, SO_REUSEADDR) | (IPPROTO_TCP, TCP_NODELAY) => 0,
        _ => ENOPROTOOPT,
    }
}

/// shutdown(fd, how): how 1 or 2 means "I will send no more".
pub fn shutdown(fd: usize, how: usize) -> isize {
    let id = match sock(fd) {
        Ok(id) => id,
        Err(e) => return e,
    };
    match how {
        0 => 0, // no more reading: nothing to do
        1 | 2 => net::shutdown(id).map_or_else(errno, |()| 0),
        _ => EINVAL,
    }
}

/// read on a socket descriptor (sysfile.rs calls this).
pub fn read(id: usize, buf: usize, len: usize) -> isize {
    let mut bytes = alloc::vec![0u8; len.min(16 * 1024)];
    match net::recv(id, &mut bytes) {
        Ok(n) => match space::write_user(root(), buf, &bytes[..n]) {
            Ok(()) => n as isize,
            Err(()) => EFAULT,
        },
        Err(e) => errno(e),
    }
}

/// write on a socket descriptor: every byte, waiting for room.
pub fn write(id: usize, buf: usize, len: usize) -> isize {
    let Ok(bytes) = space::read_user(root(), buf, len.min(64 * 1024)) else {
        return EFAULT;
    };
    let mut done = 0;
    while done < bytes.len() {
        match net::send(id, &bytes[done..]) {
            Ok(n) => done += n,
            Err(_) if done > 0 => break,
            Err(e) => return errno(e),
        }
    }
    done as isize
}

/// sendto and recvfrom without an address are write and read.
pub fn sendto(fd: usize, buf: usize, len: usize, dest: usize) -> isize {
    match sock(fd) {
        Ok(_) if dest != 0 => EINVAL, // TCP: the address is fixed
        Ok(id) => write(id, buf, len),
        Err(e) => e,
    }
}

pub fn recvfrom(fd: usize, buf: usize, len: usize) -> isize {
    match sock(fd) {
        Ok(id) => read(id, buf, len),
        Err(e) => e,
    }
}
