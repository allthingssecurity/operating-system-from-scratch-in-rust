//! Owning memory, in three steps: find the RAM and its free frames,
//! map it with paging and turn paging on, and from then on the heap.

use crate::dtb::DeviceTree;
use crate::frame::{self, FRAME};
use crate::paging::{self, R, W, X};
use crate::{heap, println, timer, uart, virtio};
use alloc::{boxed::Box, string::String, vec::Vec};

// Addresses the linker script (linker.ld) defines. Only their
// addresses mean something; there is no value behind them.
unsafe extern "C" {
    static kernel_start: u8;
    static text_end: u8;
    static rodata_end: u8;
    static kernel_end: u8;
}

/// QEMU hw/riscv/virt.c (v10.1.3): the test finisher and the PLIC
/// pages dunlin uses (priorities; enables; context 1's claim).
const DEVICES: [usize; 5] = [
    0x10_0000,
    0x0c00_0000,
    0x0c00_2000,
    0x0c20_1000,
    uart::UART0,
];

fn addr(symbol: &u8) -> usize {
    symbol as *const u8 as usize
}

/// Steps 1 and 2. `dtb` is the device tree's address, from a1.
pub fn init(dtb: usize) {
    // SAFETY: the firmware passed `dtb` in a1, and nothing writes
    // there: the frames it covers stay off the free list below.
    let tree = unsafe { DeviceTree::at(dtb) }.expect("device tree");
    let (ram, size) = tree.ram().expect("device tree: RAM");
    let ram_end = ram + size;
    let dtb_end = (dtb + tree.size()).next_multiple_of(FRAME);
    println!(
        "memory: RAM {ram:#x}..{ram_end:#x} ({} MiB), device tree at \
         {dtb:#x} ({} bytes)",
        size >> 20,
        tree.size()
    );

    // SAFETY (all four): we take the symbols' addresses only.
    let start = addr(unsafe { &kernel_start });
    let code_end = addr(unsafe { &text_end });
    let data = addr(unsafe { &rodata_end });
    let end = addr(unsafe { &kernel_end });
    // Free: after the device tree, and from the end of dunlin up to
    // it. The last range added is handed out first, lowest frame first.
    frame::add_range(dtb_end, ram_end);
    frame::add_range(end, dtb);
    println!(
        "frames: {} in all: {} firmware, {} dunlin, {} device tree, \
         {} free",
        size / FRAME,
        (start - ram) / FRAME,
        (end - start) / FRAME,
        (dtb_end - dtb) / FRAME,
        frame::free_count()
    );

    let before = frame::free_count();
    let root = frame::alloc().expect("no frame for the root table");
    paging::map_range(root, start, code_end, R | X); // code
    paging::map_range(root, code_end, data, R); // constants
    paging::map_range(root, data, end, R | W); // variables, stack
    paging::map_range(root, end, ram_end, R | W); // frames, tree
    for device in DEVICES {
        paging::map(root, device, device, R | W);
    }
    // Chapter 8: the eight virtio slots, where the disk may be.
    for slot in 0..virtio::SLOTS {
        let page = virtio::FIRST_SLOT + slot * FRAME;
        paging::map(root, page, page, R | W);
    }
    println!(
        "paging: {} frames of page tables, root at {root:#x}",
        before - frame::free_count()
    );
    paging::enable(root);
    println!("paging: on, satp = {:#x}", crate::csr::read!("satp"));
}

/// Print how the CPU turns `va` into a physical address, level by level.
pub fn show_walk(va: usize, what: &str) {
    println!(
        "paging: walk of {va:#x} ({what}): vpn {} {} {}, offset {:#x}",
        paging::vpn(va, 2),
        paging::vpn(va, 1),
        paging::vpn(va, 0),
        va & (FRAME - 1)
    );
    let pte = paging::walk(paging::root(), va, true).expect("not mapped");
    let pa = paging::pte_address(pte) + (va & (FRAME - 1));
    let may = |bit, c| if pte & bit != 0 { c } else { '-' };
    println!(
        "  -> frame {:#x} + offset = {pa:#x}, may {}{}{}",
        paging::pte_address(pte),
        may(R, 'r'),
        may(W, 'w'),
        may(X, 'x')
    );
}

/// Step 3: the heap. Put a Vec and a Box on it and say where they are.
pub fn show_heap() {
    let free = frame::free_count();
    let squares: Vec<u64> = (1..=1000).map(|n| n * n).collect();
    let name = Box::new(String::from("dunlin"));
    println!(
        "heap: Vec of {} squares at {:#x}, sum {}; Box at {:#x} holds {:?}",
        squares.len(),
        squares.as_ptr() as usize,
        squares.iter().sum::<u64>(),
        &*name as *const String as usize,
        name
    );
    println!(
        "heap: {} KiB mapped, {} frames taken from the free list",
        heap::mapped() / 1024,
        free - frame::free_count()
    );
    for page in (heap::HEAP_START..)
        .step_by(FRAME)
        .take(heap::mapped() / FRAME)
    {
        let pte = paging::walk(paging::root(), page, false).unwrap();
        println!("  page {page:#x} -> frame {:#x}", paging::pte_address(pte));
    }
}

/// The cost of a frame and of a small heap block, in `time` counts
/// (10 per microsecond). QEMU is an emulator: these are QEMU's times.
pub fn measure() {
    let n = 100_000;
    let t0 = timer::now();
    for _ in 0..n {
        let f = frame::alloc().unwrap();
        frame::free(core::hint::black_box(f));
    }
    let t1 = timer::now();
    for i in 0..n {
        drop(core::hint::black_box(Box::new(i)));
    }
    let t2 = timer::now();
    println!(
        "mem cost: {n} frame alloc+free took {} time counts",
        t1 - t0
    );
    println!("mem cost: {n} Box alloc+free took {} time counts", t2 - t1);
}
