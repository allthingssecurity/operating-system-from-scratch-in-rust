//! A task: one thread of work inside the kernel. It has its own stack
//! and, while it is not running, its saved registers: its context.

use crate::paging;
use crate::trap::TrapFrame;
use alloc::vec::Vec;
use core::arch::global_asm;

/// Each task's stack: 64 KiB, as much as the boot stack (16 KiB until
/// chapter 10: smoltcp's poll needs more, see linker.ld).
pub const STACK_SIZE: usize = 64 * 1024;

/// What a task needs back to go on where it stopped: the address to
/// go on at (ra), its stack (sp) and s0 to s11. Every other register
/// a function call may change anyway, so `switch`'s caller has
/// already saved what it needs of them on its own stack.
#[repr(C)]
#[derive(Default)]
pub struct Context {
    ra: usize,
    sp: usize,
    s: [usize; 12],
}

global_asm!(
    ".section .text",
    ".globl switch",
    "switch:", // switch(old: *mut Context, new: *const Context)
    "    sd ra, 0(a0)", // where the old task goes on: back in its caller
    "    sd sp, 8(a0)", // the old task's stack
    "    .irp n, 0,1,2,3,4,5,6,7,8,9,10,11",
    "    sd s\\n, 16+\\n*8(a0)", // s0..s11 at 16, 24, ... 104
    "    .endr",
    "    ld ra, 0(a1)", // the new task's place to go on
    "    ld sp, 8(a1)", // its stack: from here on, we are the new task
    "    .irp n, 0,1,2,3,4,5,6,7,8,9,10,11",
    "    ld s\\n, 16+\\n*8(a1)",
    "    .endr",
    "    ret", // jump to ra: into the new task
);

unsafe extern "C" {
    /// Save the running task's context in `old`, load `new`'s, and go
    /// on as the new task. Returns when some task switches back to us.
    pub fn switch(old: *mut Context, new: *const Context);
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Ready,   // in the run queue, waiting for its turn
    Running, // on the CPU now
    Blocked, // waiting for something (a key); not in the run queue
    Done,    // finished; never runs again
    Free,    // chapter 7: done and cleared away; the slot can be reused
}

impl State {
    /// For chapter 9's process list.
    pub fn name(self) -> &'static str {
        match self {
            State::Ready => "ready",
            State::Running => "running",
            State::Blocked => "blocked",
            State::Done => "done",
            State::Free => "free",
        }
    }
}

pub struct Task {
    pub name: &'static str,
    pub state: State,
    pub context: Context,
    pub entry: fn(),
    pub turns: u64, // how many times the scheduler gave it the CPU
    pub time: u64,  // `time` counts it spent on the CPU
    pub root: usize, // its page table: the kernel's, or its program's
    pub user_pc: usize, // where its program starts (0: no program)
    _stack: Vec<u8>,
}

impl Task {
    /// The code running now (kmain), adopted as a task: it already has
    /// a stack (the boot stack) and it is on the CPU.
    pub fn current(name: &'static str) -> Task {
        Task {
            name,
            state: State::Running,
            context: Context::default(), // filled in by its first switch
            entry: || {},
            turns: 1,
            time: 0,
            root: paging::root(),
            user_pc: 0,
            _stack: Vec::new(),
        }
    }

    /// A new task that will start in `start` on a fresh stack, which
    /// then calls `entry`.
    pub fn new(name: &'static str, entry: fn(), start: usize) -> Task {
        let stack = alloc::vec![0u8; STACK_SIZE];
        // The stack grows down from its end; RISC-V wants sp a multiple
        // of 16, and the heap gives 64 KiB blocks 4 KiB-aligned.
        let top = stack.as_ptr() as usize + STACK_SIZE;
        let context = Context {
            ra: start, // switch's `ret` lands here, the first time
            sp: top,
            s: [0; 12],
        };
        Task {
            name,
            state: State::Ready,
            context,
            entry,
            turns: 0,
            time: 0,
            root: paging::root(),
            user_pc: 0,
            _stack: stack,
        }
    }

    /// A task that will run a user program: the same, but its code
    /// starts below the top of its stack. The top `size_of::<TrapFrame>`
    /// bytes are where every trap from U-mode puts its trap frame.
    pub fn new_user(
        name: &'static str,
        entry: fn(),
        start: usize,
        (root, pc): (usize, usize),
    ) -> Task {
        let mut task = Task::new(name, entry, start);
        task.context.sp -= size_of::<TrapFrame>();
        task.root = root;
        task.user_pc = pc;
        task
    }

    /// Give the stack back to the heap (the task is done).
    pub fn free_stack(&mut self) {
        self._stack = Vec::new();
    }

    /// The top of the task's own stack, where a trap from its program
    /// puts the trap frame.
    pub fn stack_top(&self) -> usize {
        self._stack.as_ptr() as usize + STACK_SIZE
    }
}
