# War stories, chapter 4

## The root page table landed after the device tree

First boot of the frame allocator: `paging: ... root at 0x87e02000`, just above the device tree, near the top of
RAM, where the plan said `0x8021_3000`, right after dunlin. The free list was right; the order was not. `memory.rs`
added the range below the device tree first and the range above it second, and a free list hands out the last frame
pushed first. Swapping the two `add_range` calls put the low range on top, and the root moved to `0x8021_3000`
(results/raw/ch04-run-mac.txt). Nothing was wrong with either address; the low one just makes the printed walk and
figure 4.1 easier to read.

## A Box slower than a 4 KiB frame

The first timing run (debug build) said a `Box::new` plus `drop` costs about 1.2 us and a frame `alloc` plus `free`,
which zeroes 4 KiB, about 0.8 us. A release build of the same code: 26 ns for the `Box`, 466 ns for the frame. The
debug build keeps every small function of `alloc` and of dunlin a real call; the zeroing is a single call to an
already-optimised `memset` (results/raw/ch04-mem-cost-mac.txt). The chapter shows both.
