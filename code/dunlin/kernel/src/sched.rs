//! The scheduler: which task runs next. Ready tasks wait in a run
//! queue and take turns in order (round robin); the timer's tick ends
//! a turn when preemption is on.

use crate::lock::SpinLock;
use crate::task::{Context, State, Task, switch};
use crate::trap::TrapFrame;
use crate::{paging, println, timer, trap};
use alloc::{boxed::Box, collections::VecDeque, vec::Vec};
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

// Each task in its own Box: a context must stay where it is when the
// Vec grows and moves, because `switch` holds pointers to it.
#[allow(clippy::vec_box)]
pub struct Scheduler {
    tasks: Vec<Box<Task>>,  // every task, by number; 0 is main
    queue: VecDeque<usize>, // the run queue: ready tasks, next first
    current: usize,         // the task on the CPU
    since: u64,             // `time` when it got the CPU
}

/// The timer's handler takes this lock too, so tasks take it only
/// with interrupts off (lock_irq), or the handler could spin forever.
static SCHED: SpinLock<Scheduler> = SpinLock::new(Scheduler {
    tasks: Vec::new(),
    queue: VecDeque::new(),
    current: 0,
    since: 0,
});

/// Does a tick end the running task's turn?
static PREEMPT: AtomicBool = AtomicBool::new(false);

pub fn set_preemption(on: bool) {
    PREEMPT.store(on, Relaxed);
}

/// Make the code running now (kmain) task 0, "main".
pub fn init() {
    let mut s = SCHED.lock_irq();
    s.tasks.push(Box::new(Task::current("main")));
    s.since = timer::now();
}

/// A new task that runs `entry`, at the back of the run queue.
pub fn spawn(name: &'static str, entry: fn()) -> usize {
    let task = Task::new(name, entry, task_start as *const () as usize);
    add(task)
}

/// A new task that runs a user program: its page table is `root`, and
/// it starts in U-mode at `pc` (user::enter does the jump).
pub fn spawn_user(name: &'static str, root: usize, pc: usize) -> usize {
    let start = task_start as *const () as usize;
    add(Task::new_user(name, crate::user::enter, start, (root, pc)))
}

/// Chapter 7: a process's task, which starts by returning to U-mode
/// with `frame` (a copy of its parent's for fork; a fresh one for the
/// first process), as if from a trap.
pub fn spawn_frame(name: &'static str, root: usize, frame: TrapFrame) -> usize {
    let start = task_start as *const () as usize;
    let task = Task::new_user(name, crate::user::resume, start, (root, 0));
    let at = task.stack_top() - size_of::<TrapFrame>();
    // SAFETY: the top of the new task's own stack, where `resume` looks
    // for its frame; nobody else uses that stack yet.
    unsafe { (at as *mut TrapFrame).write(frame) };
    add(task)
}

fn add(task: Task) -> usize {
    let task = Box::new(task);
    let mut s = SCHED.lock_irq();
    // Chapter 7: processes come and go, so reuse a free slot.
    let id = match s.tasks.iter().position(|t| t.state == State::Free) {
        Some(id) => {
            s.tasks[id] = task;
            id
        }
        None => {
            s.tasks.push(task);
            s.tasks.len() - 1
        }
    };
    s.queue.push_back(id);
    id
}

/// exec: task `id` now runs program `name` in the page table `root`.
pub fn set_program(id: usize, name: &'static str, root: usize) {
    let mut s = SCHED.lock_irq();
    s.tasks[id].name = name;
    s.tasks[id].root = root;
}

/// A done task's slot becomes free, and its stack goes back to the
/// heap. Only for a task that is done: its stack is no longer in use.
pub fn free(id: usize) {
    let mut s = SCHED.lock_irq();
    assert!(s.tasks[id].state == State::Done, "freeing a live task");
    s.tasks[id].state = State::Free;
    s.tasks[id].free_stack();
}

impl Scheduler {
    /// The running task stops (it becomes `now`) and the next in the
    /// queue starts. Returns the two contexts to switch between and the
    /// new task's page table, or None if the same task goes on.
    fn next(
        &mut self,
        now: State,
    ) -> Option<(*mut Context, *const Context, usize)> {
        let old = self.current;
        let t = timer::now();
        self.tasks[old].time += t - self.since;
        self.since = t;
        self.tasks[old].state = now;
        if now == State::Ready {
            self.queue.push_back(old); // round robin: to the back
        }
        let new = self.queue.pop_front().expect("main is never blocked");
        self.tasks[new].state = State::Running;
        if new == old {
            return None;
        }
        self.tasks[new].turns += 1;
        self.current = new;
        let root = self.tasks[new].root;
        Some((&mut self.tasks[old].context, &self.tasks[new].context, root))
    }
}

/// Stop the running task as `now` and switch to the next one.
fn switch_away(now: State) {
    let were_on = trap::interrupts_off();
    // The guard is dropped at the end of this line: we never hold the
    // lock across a switch. Interrupts stay off until we run again.
    let pair = SCHED.lock().next(now);
    if let Some((old, new, root)) = pair {
        // Each task sees its own program's pages (if it has one) and
        // the kernel, which every page table maps the same way.
        paging::switch_to(root);
        // SAFETY: both contexts live in boxed tasks that are never
        // freed, and interrupts are off, so nothing runs in between.
        unsafe { switch(old, new) };
    }
    trap::restore_interrupts(were_on);
}

/// Give up the CPU on purpose; come back after the others had a turn.
pub fn yield_now() {
    switch_away(State::Ready);
}

/// Called by the timer's handler on every tick (interrupts are off).
pub fn on_tick() {
    if PREEMPT.load(Relaxed) {
        // Our trap frame, sstatus and its SPP included, waits on this
        // task's stack until the task runs again.
        yield_now();
    }
}

/// Sleep until `wake`. The caller turned interrupts off before it
/// checked what it waits for, so a wake cannot slip in before this.
pub fn block() {
    switch_away(State::Blocked);
}

/// Put a blocked task back in the run queue.
pub fn wake(id: usize) {
    let mut s = SCHED.lock_irq();
    if s.tasks[id].state == State::Blocked {
        s.tasks[id].state = State::Ready;
        s.queue.push_back(id);
    }
}

/// Chapter 9: is task `id` running, ready, blocked or done?
pub fn state(id: usize) -> State {
    SCHED.lock_irq().tasks[id].state
}

pub fn current() -> usize {
    SCHED.lock_irq().current
}

/// A task's name, page table, program start and the top of its stack.
pub fn task(id: usize) -> (&'static str, usize, usize, usize) {
    let s = SCHED.lock_irq();
    let t = &s.tasks[id];
    (t.name, t.root, t.user_pc, t.stack_top())
}

/// The end of a task: it never runs again. (Its stack stays: we are
/// still on it while we switch away.)
pub fn exit() -> ! {
    switch_away(State::Done);
    unreachable!("a finished task ran again");
}

/// A new task's first instructions: `switch` returns here.
extern "C" fn task_start() -> ! {
    let entry = {
        let s = SCHED.lock();
        s.tasks[s.current].entry
    };
    // The switch that brought us here ran with interrupts off, and the
    // code that would turn them back on is in the task we came from.
    trap::enable_interrupts();
    entry();
    exit()
}

/// Main waits until every task in `ids` is done. When nobody else is
/// ready, main is the idle task: it sleeps in wfi until an interrupt.
pub fn wait(ids: &[usize]) {
    loop {
        let (done, alone) = {
            let s = SCHED.lock_irq();
            let done = ids.iter().all(|&i| s.tasks[i].state == State::Done);
            (done, s.queue.is_empty())
        };
        if done {
            return;
        }
        if alone {
            // SAFETY: wfi only pauses the CPU until an interrupt.
            unsafe { core::arch::asm!("wfi") };
        }
        yield_now();
    }
}

/// Each task's turns and time on the CPU, as a table.
pub fn report() {
    let s = SCHED.lock_irq();
    let total: u64 = s.tasks.iter().map(|t| t.time).sum();
    println!("task    turns  time on CPU   share");
    for t in &s.tasks {
        let permille = t.time * 1000 / total; // no fractions in dunlin
        println!(
            "{:<6} {:>6}  {:>8} ms  {:>3}.{} %",
            t.name,
            t.turns,
            t.time / 10_000, // 10,000 counts per ms
            permille / 10,
            permille % 10
        );
    }
}
