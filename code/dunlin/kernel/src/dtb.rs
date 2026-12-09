//! The device tree: QEMU's description of the machine, which the
//! firmware hands us in register a1. We read just one fact from it:
//! where the RAM is and how big it is.
//!
//! Format: the Devicetree Specification v0.4, chapter 5 ("Flattened
//! Devicetree (DTB) Format"). Every number in it is big-endian.

/// The first four bytes of every device tree.
const MAGIC: u32 = 0xd00d_feed;

/// The tokens of the structure block (Devicetree spec 5.4.1).
const BEGIN_NODE: u32 = 1; // then the node's name, NUL-terminated
const END_NODE: u32 = 2;
const PROP: u32 = 3; // then length, name offset, value
const NOP: u32 = 4;
const END: u32 = 9;

/// A device tree in memory, checked to start with the magic number.
pub struct DeviceTree<'a> {
    blob: &'a [u8],
}

/// The big-endian u32 at byte `at`, or None past the end.
fn be32(blob: &[u8], at: usize) -> Option<u32> {
    let bytes = blob.get(at..at + 4)?;
    Some(u32::from_be_bytes(bytes.try_into().unwrap()))
}

/// Two big-endian u32s, high one first: one 64-bit number.
fn be64(blob: &[u8], at: usize) -> Option<u64> {
    Some((be32(blob, at)? as u64) << 32 | be32(blob, at + 4)? as u64)
}

impl<'a> DeviceTree<'a> {
    /// Look at the device tree at `addr`.
    ///
    /// # Safety
    /// `addr` must be the address the firmware passed in a1, and the
    /// memory it covers must stay untouched while we use it.
    pub unsafe fn at(addr: usize) -> Result<DeviceTree<'a>, &'static str> {
        // SAFETY: the caller promises a device tree is at addr; its
        // header is 40 bytes, and its second word is its total size.
        let header =
            unsafe { core::slice::from_raw_parts(addr as *const u8, 40) };
        if be32(header, 0) != Some(MAGIC) {
            return Err("no device tree (bad magic number)");
        }
        let size = be32(header, 4).unwrap() as usize;
        // SAFETY: as above; `size` bytes is the whole tree.
        let blob =
            unsafe { core::slice::from_raw_parts(addr as *const u8, size) };
        Ok(DeviceTree { blob })
    }

    /// The tree's size in bytes, from its header.
    pub fn size(&self) -> usize {
        self.blob.len()
    }

    /// The first RAM region: (start address, size in bytes), from the
    /// `reg` property of the node `/memory@...`.
    pub fn ram(&self) -> Result<(usize, usize), &'static str> {
        let b = self.blob;
        let bad = "device tree: cut short";
        let structs = be32(b, 8).ok_or(bad)? as usize;
        let strings = be32(b, 12).ok_or(bad)? as usize;
        let (mut at, mut depth, mut in_memory) = (structs, 0, false);
        loop {
            let token = be32(b, at).ok_or(bad)?;
            at += 4;
            match token {
                BEGIN_NODE => {
                    let name = b.get(at..).ok_or(bad)?;
                    let len = name.iter().position(|&c| c == 0).ok_or(bad)?;
                    depth += 1;
                    // depth 1 is the root, so its children are at 2.
                    in_memory =
                        depth == 2 && name[..len].starts_with(b"memory");
                    at += (len + 1).next_multiple_of(4); // padded to 4
                }
                END_NODE => {
                    depth -= 1;
                    in_memory = false;
                }
                PROP => {
                    let len = be32(b, at).ok_or(bad)? as usize;
                    let name_at =
                        strings + be32(b, at + 4).ok_or(bad)? as usize;
                    let value = b.get(at + 8..at + 8 + len).ok_or(bad)?;
                    let name = b.get(name_at..).ok_or(bad)?;
                    if in_memory && name.starts_with(b"reg\0") {
                        // QEMU's root says #address-cells = <2> and
                        // #size-cells = <2>: two 64-bit numbers.
                        let odd = "device tree: odd memory reg";
                        let start = be64(value, 0).ok_or(odd)?;
                        let size = be64(value, 8).ok_or(odd)?;
                        return Ok((start as usize, size as usize));
                    }
                    at += 8 + len.next_multiple_of(4);
                }
                NOP => {}
                END => return Err("device tree: no memory node"),
                _ => return Err("device tree: unknown token"),
            }
        }
    }
}
