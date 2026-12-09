//! File descriptors. Every process has a table of open things; a file
//! descriptor is a small number, an index into it. The thing behind a
//! number may be the console, a file on the disk (chapter 8's open
//! file) or one end of a pipe, and read, write and close work the
//! same on all of them. fork copies the table, exec keeps it, exit
//! closes it. Chapter 10: a socket is one more kind of open file.

use crate::lock::SpinLock;
use crate::open::Open;
use crate::pipe::Pipe;
use alloc::sync::Arc;

/// What an open file descriptor stands for.
pub enum File {
    Console,
    Disk(SpinLock<Open>), // chapter 8's open file: inode and offset
    PipeRead(Arc<Pipe>),
    PipeWrite(Arc<Pipe>),
    Socket(usize), // chapter 10: a network connection (net.rs)
    // Chapter 11: Linux's /dev/null (reads end at once, writes vanish)
    // and /dev/zero (reads give zeros).
    Null,
    Zero,
}

/// Slots per process: descriptors 0 to 15.
pub const MAX: usize = 16;

/// One process's table. Two slots (in one process or two) may hold
/// the same open file: Arc counts them, and the file is closed when
/// the last one goes.
pub type Table = [Option<Arc<File>>; MAX];

/// The first process's table: 0, 1 and 2 are the console. Everyone
/// else gets a copy of their parent's.
pub fn console_table() -> Table {
    let console = Arc::new(File::Console);
    let mut table: Table = Default::default();
    for slot in &mut table[..3] {
        *slot = Some(console.clone());
    }
    table
}

impl Drop for File {
    /// The last descriptor for this open file is gone.
    fn drop(&mut self) {
        match self {
            File::PipeRead(p) => p.close(false),
            File::PipeWrite(p) => p.close(true),
            File::Socket(id) => crate::net::close(*id),
            _ => {}
        }
    }
}

impl File {
    /// A short description, for the process list.
    pub fn describe(&self) -> alloc::string::String {
        match self {
            File::Console => "console".into(),
            File::Disk(o) => alloc::format!("inode {}", o.lock_irq().inode),
            File::PipeRead(p) => alloc::format!("pipe {} read", p.id),
            File::PipeWrite(p) => alloc::format!("pipe {} write", p.id),
            File::Socket(id) => alloc::format!("socket {id}"),
            File::Null => "/dev/null".into(),
            File::Zero => "/dev/zero".into(),
        }
    }
}
