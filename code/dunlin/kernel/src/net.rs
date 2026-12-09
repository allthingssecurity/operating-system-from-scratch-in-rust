//! TCP/IP for dunlin, from the smoltcp library: our card (net_card.rs)
//! is smoltcp's Device, the timer's tick and the card's interrupt call
//! `poll`, and dunlin's sockets are smoltcp TCP sockets, numbered.

use crate::lock::SpinLock;
use crate::net_card::{self, MAX_FRAME};
use crate::{println, sched, timer, trap, virtio};
use alloc::{vec, vec::Vec};
use smoltcp::iface::{Config, Interface, PollResult, SocketHandle, SocketSet};
use smoltcp::phy::{Device, DeviceCapabilities, Medium, RxToken, TxToken};
use smoltcp::socket::{icmp, tcp};
use smoltcp::time::{Duration, Instant};
use smoltcp::wire::{EthernetAddress, IpAddress, IpCidr, Ipv4Address};

/// QEMU's user network (qemu-options.hx): the machine is 10.0.2.15,
/// the router QEMU plays is 10.0.2.2, in 10.0.2.0/24.
pub const ADDRESS: Ipv4Address = Ipv4Address::new(10, 0, 2, 15);
pub const GATEWAY: Ipv4Address = Ipv4Address::new(10, 0, 2, 2);

/// Each TCP socket's two buffers: bytes received and not yet read,
/// bytes written and not yet acknowledged.
const BUFFER: usize = 16 * 1024;
/// The most connections a listening socket keeps waiting for accept.
const MAX_BACKLOG: usize = 4;
/// Local ports for connect: 49152 and up, the range RFC 6335 leaves
/// for this.
const FIRST_PORT: u16 = 49152;

/// The card as smoltcp sees it: frames in, frames out.
struct Wire;

/// A received frame, copied out of the card's buffer.
struct Rx {
    frame: [u8; MAX_FRAME],
    len: usize,
}

/// The right to send one frame.
struct Tx;

impl Device for Wire {
    type RxToken<'a> = Rx;
    type TxToken<'a> = Tx;

    fn receive(&mut self, _now: Instant) -> Option<(Rx, Tx)> {
        let mut rx = Rx {
            frame: [0; MAX_FRAME],
            len: 0,
        };
        rx.len = net_card::receive(&mut rx.frame)?;
        Some((rx, Tx))
    }

    fn transmit(&mut self, _now: Instant) -> Option<Tx> {
        net_card::can_send().then_some(Tx)
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut caps = DeviceCapabilities::default();
        caps.medium = Medium::Ethernet;
        caps.max_transmission_unit = MAX_FRAME;
        caps.max_burst_size = Some(virtio::QUEUE);
        caps
    }
}

impl RxToken for Rx {
    fn consume<R, F: FnOnce(&[u8]) -> R>(self, f: F) -> R {
        f(&self.frame[..self.len])
    }
}

impl TxToken for Tx {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, len: usize, f: F) -> R {
        let mut frame = [0u8; MAX_FRAME];
        let r = f(&mut frame[..len]);
        net_card::send(&frame[..len]); // full: lost, and TCP resends
        r
    }
}

/// One of dunlin's sockets, as the system calls see it.
enum Sock {
    New { port: u16 }, // after socket, bind
    Listen { port: u16, queue: Vec<SocketHandle> }, // after listen
    Stream(SocketHandle), // a connection
}

struct Net {
    iface: Interface,
    sockets: SocketSet<'static>, // smoltcp's sockets
    socks: Vec<Option<Sock>>,    // ours, by number
    closing: Vec<SocketHandle>,  // closed by us, still saying goodbye
    waiters: Vec<usize>,         // tasks blocked on a socket
    next_port: u16,
}

/// The tick and the card's interrupt take this lock too: lock_irq.
static NET: SpinLock<Option<Net>> = SpinLock::new(None);

/// smoltcp's clock: microseconds since the machine started.
fn now() -> Instant {
    Instant::from_micros((timer::now() / (timer::TIMEBASE / 1_000_000)) as i64)
}

/// Bring the interface up: our MAC address, 10.0.2.15/24, and the
/// gateway for every address outside 10.0.2.0/24.
pub fn init() {
    let mac = EthernetAddress(net_card::mac());
    let mut config = Config::new(mac.into());
    config.random_seed = timer::now(); // for TCP's first numbers
    let mut iface = Interface::new(config, &mut Wire, now());
    iface.update_ip_addrs(|addrs| {
        addrs.push(IpCidr::new(ADDRESS.into(), 24)).unwrap();
    });
    iface.routes_mut().add_default_ipv4_route(GATEWAY).unwrap();
    println!("net: {ADDRESS}/24, gateway {GATEWAY}");
    *NET.lock_irq() = Some(Net {
        iface,
        sockets: SocketSet::new(vec![]),
        socks: Vec::new(),
        closing: Vec::new(),
        waiters: Vec::new(),
        next_port: FIRST_PORT,
    });
}

/// Let smoltcp do its work: take the frames that came in, answer
/// them, send what sockets have queued, resend what was lost. Called
/// on every tick and every interrupt from the card, and after every
/// socket call. Wakes the tasks waiting on a socket if anything
/// changed.
pub fn poll() {
    let mut guard = NET.lock_irq();
    let Some(n) = guard.as_mut() else { return };
    let changed = n.iface.poll(now(), &mut Wire, &mut n.sockets);
    // Connections we closed are forgotten once TCP is done with them.
    let sockets = &mut n.sockets;
    n.closing.retain(|&h| {
        let state = sockets.get::<tcp::Socket>(h).state();
        let done = matches!(state, tcp::State::Closed | tcp::State::TimeWait);
        if done {
            sockets.remove(h);
        }
        !done
    });
    if changed == PollResult::None {
        return;
    }
    let waiters = core::mem::take(&mut n.waiters);
    drop(guard);
    for id in waiters {
        sched::wake(id);
    }
}

/// Run `f` on the network until it returns an answer. In between, the
/// calling task sleeps until a poll changes something.
fn wait_for<R>(mut f: impl FnMut(&mut Net) -> Option<R>) -> R {
    loop {
        let were_on = trap::interrupts_off();
        let mut guard = NET.lock();
        let n = guard.as_mut().expect("no network");
        if let Some(r) = f(n) {
            drop(guard);
            trap::restore_interrupts(were_on);
            poll(); // send what `f` queued now, not at the next tick
            return r;
        }
        n.waiters.push(sched::current());
        drop(guard);
        sched::block(); // interrupts stay off from the check to here
        trap::restore_interrupts(were_on);
    }
}

/// What can go wrong, as the system calls report it.
#[derive(Debug)]
pub enum Error {
    BadState, // not a socket in the right state for this call
    InUse,    // another socket has this port
    Refused,  // the other side said no, or never answered
    Closed,   // the other side will not take more bytes
}

/// A new socket, not connected to anything: its number.
pub fn socket() -> usize {
    let mut guard = NET.lock_irq();
    let n = guard.as_mut().expect("no network");
    let sock = Some(Sock::New { port: 0 });
    match n.socks.iter().position(|s| s.is_none()) {
        Some(i) => {
            n.socks[i] = sock;
            i
        }
        None => {
            n.socks.push(sock);
            n.socks.len() - 1
        }
    }
}

fn tcp_socket() -> tcp::Socket<'static> {
    let rx = tcp::SocketBuffer::new(vec![0; BUFFER]);
    let tx = tcp::SocketBuffer::new(vec![0; BUFFER]);
    tcp::Socket::new(rx, tx)
}

/// bind: this socket will use `port`.
pub fn bind(id: usize, port: u16) -> Result<(), Error> {
    let mut guard = NET.lock_irq();
    let n = guard.as_mut().expect("no network");
    let taken = n.socks.iter().flatten().any(|s| match s {
        Sock::New { port: p } | Sock::Listen { port: p, .. } => *p == port,
        Sock::Stream(_) => false,
    });
    match n.socks.get_mut(id) {
        Some(Some(Sock::New { port: p })) if *p == 0 && !taken => {
            *p = port;
            Ok(())
        }
        Some(Some(Sock::New { .. })) => Err(Error::InUse),
        _ => Err(Error::BadState),
    }
}

/// listen: wait for connections on the bound port. smoltcp's sockets
/// each take one connection, so a listening socket of ours is a few
/// of theirs, all listening on the same port.
pub fn listen(id: usize, backlog: usize) -> Result<(), Error> {
    let mut guard = NET.lock_irq();
    let n = guard.as_mut().expect("no network");
    let port = match n.socks.get(id) {
        Some(Some(Sock::New { port })) if *port != 0 => *port,
        _ => return Err(Error::BadState),
    };
    let mut queue = Vec::new();
    for _ in 0..backlog.clamp(1, MAX_BACKLOG) {
        let mut s = tcp_socket();
        s.listen(port).map_err(|_| Error::BadState)?;
        queue.push(n.sockets.add(s));
    }
    n.socks[id] = Some(Sock::Listen { port, queue });
    Ok(())
}

/// accept: wait for a connection on a listening socket. Returns the
/// new socket's number and who is on the other end.
pub fn accept(id: usize) -> Result<(usize, Ipv4Address, u16), Error> {
    wait_for(|n| {
        let Some(Some(Sock::Listen { port, queue })) = n.socks.get_mut(id)
        else {
            return Some(Err(Error::BadState));
        };
        let port = *port;
        // A connection is ready once its handshake is done.
        let ready = queue.iter().position(|&h| {
            let s = n.sockets.get::<tcp::Socket>(h);
            s.is_active() && s.state() != tcp::State::SynReceived
        })?;
        let h = queue.remove(ready);
        // A fresh listener takes its place in the queue.
        let mut fresh = tcp_socket();
        fresh.listen(port).ok()?;
        let fresh = n.sockets.add(fresh);
        if let Some(Some(Sock::Listen { queue, .. })) = n.socks.get_mut(id) {
            queue.push(fresh);
        }
        let peer = n.sockets.get::<tcp::Socket>(h).remote_endpoint()?;
        let IpAddress::Ipv4(addr) = peer.addr;
        let new = n.socks.iter().position(|s| s.is_none());
        let new = new.unwrap_or_else(|| {
            n.socks.push(None);
            n.socks.len() - 1
        });
        n.socks[new] = Some(Sock::Stream(h));
        Some(Ok((new, addr, peer.port)))
    })
}

/// connect: open a connection to `addr`:`port` and wait until the
/// other side has answered.
pub fn connect(id: usize, addr: Ipv4Address, port: u16) -> Result<(), Error> {
    {
        let mut guard = NET.lock_irq();
        let n = guard.as_mut().expect("no network");
        if !matches!(n.socks.get(id), Some(Some(Sock::New { .. }))) {
            return Err(Error::BadState);
        }
        let local = n.next_port;
        n.next_port = n.next_port.checked_add(1).unwrap_or(FIRST_PORT);
        let mut s = tcp_socket();
        // Give up after 5 s without an answer (smoltcp then closes).
        s.set_timeout(Some(Duration::from_secs(5)));
        let cx = n.iface.context();
        s.connect(cx, (addr, port), local)
            .map_err(|_| Error::BadState)?;
        let h = n.sockets.add(s);
        n.socks[id] = Some(Sock::Stream(h));
    }
    poll(); // the first packet goes out now
    wait_for(|n| {
        let h = stream(n, id)?;
        match n.sockets.get::<tcp::Socket>(h).state() {
            tcp::State::SynSent | tcp::State::SynReceived => None,
            tcp::State::Closed => Some(Err(Error::Refused)),
            _ => Some(Ok(())),
        }
    })
}

fn stream(n: &Net, id: usize) -> Option<SocketHandle> {
    match n.socks.get(id) {
        Some(Some(Sock::Stream(h))) => Some(*h),
        _ => None,
    }
}

/// read on a socket: wait for bytes, take up to `buf.len()`. 0 means
/// the other side has closed and everything it sent was read.
pub fn recv(id: usize, buf: &mut [u8]) -> Result<usize, Error> {
    wait_for(|n| {
        let Some(h) = stream(n, id) else {
            return Some(Err(Error::BadState));
        };
        let s = n.sockets.get_mut::<tcp::Socket>(h);
        if s.can_recv() {
            Some(s.recv_slice(buf).map_err(|_| Error::Closed))
        } else if !s.may_recv() {
            Some(Ok(0)) // the end
        } else {
            None
        }
    })
}

/// write on a socket: wait for room, queue as many bytes as fit.
pub fn send(id: usize, bytes: &[u8]) -> Result<usize, Error> {
    wait_for(|n| {
        let Some(h) = stream(n, id) else {
            return Some(Err(Error::BadState));
        };
        let s = n.sockets.get_mut::<tcp::Socket>(h);
        if !s.may_send() {
            Some(Err(Error::Closed))
        } else if s.can_send() {
            Some(s.send_slice(bytes).map_err(|_| Error::Closed))
        } else {
            None
        }
    })
}

/// shutdown: no more bytes from us; the other side reads an end.
pub fn shutdown(id: usize) -> Result<(), Error> {
    {
        let mut guard = NET.lock_irq();
        let n = guard.as_mut().expect("no network");
        let h = stream(n, id).ok_or(Error::BadState)?;
        n.sockets.get_mut::<tcp::Socket>(h).close();
    }
    poll();
    Ok(())
}

/// The last file descriptor for socket `id` is gone. A connection ends
/// politely (what we queued still goes out, then the goodbye); a
/// listening socket's waiting connections are dropped.
pub fn close(id: usize) {
    {
        let mut guard = NET.lock_irq();
        let Some(n) = guard.as_mut() else { return };
        match n.socks.get_mut(id).and_then(|s| s.take()) {
            Some(Sock::Stream(h)) => {
                n.sockets.get_mut::<tcp::Socket>(h).close();
                n.closing.push(h);
            }
            Some(Sock::Listen { queue, .. }) => {
                for h in queue {
                    n.sockets.get_mut::<tcp::Socket>(h).abort();
                    n.closing.push(h);
                }
            }
            _ => {}
        }
    }
    poll();
}

/// Chapter 10's first smoltcp run, from kmain: ping the gateway
/// `count` times. ICMP echo (RFC 792): type 8, code 0, a checksum, an
/// identifier and a sequence number, then any bytes; the answer is
/// type 0 with the same bytes.
pub fn ping(count: u16) {
    const IDENT: u16 = 0xd0d0;
    let data = b"dunlin ping";
    let socket = {
        let rx = icmp::PacketBuffer::new(
            vec![icmp::PacketMetadata::EMPTY; 4],
            vec![0; 256],
        );
        let tx = icmp::PacketBuffer::new(
            vec![icmp::PacketMetadata::EMPTY; 4],
            vec![0; 256],
        );
        let mut s = icmp::Socket::new(rx, tx);
        s.bind(icmp::Endpoint::Ident(IDENT)).unwrap();
        NET.lock_irq().as_mut().unwrap().sockets.add(s)
    };
    let mut times = [0u64; 8];
    for seq in 0..count {
        let mut echo = vec![8, 0, 0, 0];
        echo.extend_from_slice(&IDENT.to_be_bytes());
        echo.extend_from_slice(&seq.to_be_bytes());
        echo.extend_from_slice(data);
        let sum = checksum(&echo);
        echo[2..4].copy_from_slice(&sum.to_be_bytes());
        let sent = timer::now();
        {
            let mut guard = NET.lock_irq();
            let n = guard.as_mut().unwrap();
            let s = n.sockets.get_mut::<icmp::Socket>(socket);
            s.send_slice(&echo, GATEWAY.into()).unwrap();
        }
        poll();
        // main cannot block (it is the idle task): wait in wfi.
        let deadline = sent + timer::TIMEBASE; // one second
        let reply = loop {
            let mut buf = [0u8; 64];
            let got = {
                let mut guard = NET.lock_irq();
                let n = guard.as_mut().unwrap();
                let s = n.sockets.get_mut::<icmp::Socket>(socket);
                s.recv_slice(&mut buf).ok()
            };
            if let Some((len, from)) = got {
                break Some((buf, len, from));
            }
            if timer::now() > deadline {
                break None;
            }
            // SAFETY: wfi only pauses until an interrupt.
            unsafe { core::arch::asm!("wfi") };
        };
        match reply {
            Some((b, len, from)) => {
                let same = len == echo.len() && b[8..len] == echo[8..];
                println!(
                    "net: ping {GATEWAY} seq {seq}: type {} from {from}, \
                     {len} bytes, data {}",
                    b[0],
                    if same { "the same" } else { "different" }
                );
                times[seq as usize % 8] = timer::now() - sent;
            }
            None => println!("net: ping {GATEWAY} seq {seq}: no answer"),
        }
    }
    NET.lock_irq().as_mut().unwrap().sockets.remove(socket);
    println!(
        "net: {} interrupts from the card",
        net_card::rx_interrupts()
    );
    // Times go on a line of their own: they change from run to run.
    for (seq, t) in times.iter().take(count as usize).enumerate() {
        println!("net: ping seq {seq}: {} us", t / 10);
    }
}

/// The Internet checksum (RFC 1071): the ones' complement of the
/// ones' complement sum of the 16-bit words.
pub fn checksum(bytes: &[u8]) -> u16 {
    let mut sum = 0u32;
    for pair in bytes.chunks(2) {
        let hi = pair[0] as u32;
        let lo = pair.get(1).copied().unwrap_or(0) as u32;
        sum += hi << 8 | lo;
    }
    while sum > 0xffff {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}
