//! Single-CPU timer-preemptible kernel tasks. Only the dispatcher owns mappings.
//! A task returns to the dispatcher on a timer tick, sleep, yield or exit.
use super::{
    frames::Pool,
    interrupts::ticks,
    paging::{Stacks, SLOTS, STACK_SIZE},
};
use core::{
    arch::{asm, global_asm},
    sync::atomic::{AtomicUsize, Ordering},
};

const EXIT: u64 = u64::MAX;
pub(super) const PREEMPT: u64 = EXIT - 1;
// Zero on the dispatcher. A running task always returns to the most recent
// dispatch frame, including when resumed through a suspended IRQ handler.
pub(super) static DISPATCH_SP: AtomicUsize = AtomicUsize::new(0);
#[repr(C)]
pub(super) struct Transfer {
    sp: usize,
    delay: u64,
}

// SysV returns Transfer in RAX:RDX. Save the callee-saved registers and
// FP/SIMD environment on the outgoing stack. Keep interrupts masked while changing stack ownership.
global_asm!(r#"
.text
.globl xinyi_switch
xinyi_switch:
    pushfq
    cli
    push rbp
    push rbx
    push r12
    push r13
    push r14
    push r15
    sub rsp, 512
    fxsave64 [rsp]
    mov rax, rsp
    mov rdx, rsi
    test rdi, rdi
    jz return_dispatch
    mov [rip + {dispatcher}], rsp
    jmp switch_stack
return_dispatch:
    xchg [rip + {dispatcher}], rdi
switch_stack:
    mov rsp, rdi
    fxrstor64 [rsp]
    add rsp, 512
    pop r15
    pop r14
    pop r13
    pop r12
    pop rbx
    pop rbp
    popfq
    ret
xinyi_first:
    mov rdi, r12
    mov rsi, r13
    call {start}
    ud2
"#,start=sym start,dispatcher=sym DISPATCH_SP);
extern "sysv64" {
    pub(super) fn xinyi_switch(sp: usize, delay: u64) -> Transfer;
    fn xinyi_first();
}
pub(super) type Entry = extern "sysv64" fn(&mut Context, usize);
pub(super) struct Context {
    _private: (),
}
impl Context {
    pub(super) fn sleep(&mut self, delay: u32) {
        unsafe {
            xinyi_switch(0, delay as u64);
        }
    }
}
extern "sysv64" fn start(entry: Entry, arg: usize) -> ! {
    let mut ctx = Context { _private: () };
    entry(&mut ctx, arg);
    unsafe {
        xinyi_switch(0, EXIT);
    }
    unreachable!()
}

#[derive(Clone, Copy)]
struct Task {
    sp: usize,
    wake: u64,
}
pub struct Scheduler {
    stacks: Stacks,
    tasks: [Option<Task>; SLOTS],
    pub completed: usize,
    pub switches: usize,
    pub preemptions: usize,
}

impl Scheduler {
    pub fn new(stacks: Stacks) -> Self {
        Self {
            stacks,
            tasks: [None; SLOTS],
            completed: 0,
            switches: 0,
            preemptions: 0,
        }
    }
    pub fn active(&self) -> usize {
        self.tasks.iter().flatten().count()
    }
    pub(super) fn spawn(&mut self, pool: &mut Pool<'_>, entry: Entry, arg: usize) -> bool {
        let Some(slot) = self.tasks.iter().position(Option::is_none) else {
            return false;
        };
        if !self.stacks.map(slot, pool) {
            return false;
        }
        // Mirror xinyi_switch's saved frame, including its return address.
        let sp = Stacks::bottom(slot) + STACK_SIZE - 576;
        unsafe {
            asm!("fxsave64 [{}]",in(reg)sp,options(nostack));
            let regs = (sp + 512) as *mut usize;
            regs.add(2).write(arg);
            regs.add(3).write(entry as usize);
            let flags: usize;
            asm!("pushfq","pop {}",out(reg)flags);
            regs.add(6).write(flags);
            regs.add(7).write(xinyi_first as *const () as usize);
        }
        self.tasks[slot] = Some(Task { sp, wake: ticks() });
        true
    }
    // One turn per runnable task, then give the console a chance to read input.
    pub fn round(&mut self, pool: &mut Pool<'_>) -> bool {
        let mut ready = false;
        for (slot, state) in self.tasks.iter_mut().enumerate() {
            let Some(task) = state else { continue };
            if (ticks().wrapping_sub(task.wake) as i64) < 0 {
                continue;
            }
            let result = unsafe { xinyi_switch(task.sp, 0) };
            self.switches += 1;
            if result.delay == EXIT {
                *state = None;
                unsafe {
                    self.stacks.unmap(slot, pool);
                }
                self.completed += 1;
            } else {
                task.sp = result.sp;
                let delay = if result.delay == PREEMPT {
                    self.preemptions += 1;
                    0
                } else {
                    result.delay
                };
                task.wake = ticks().wrapping_add(delay);
                ready |= delay == 0;
            }
        }
        ready
    }
    pub fn demo(&mut self, pool: &mut Pool<'_>, busy: bool) -> bool {
        if self.active() != 0 || pool.available() < 2 * (STACK_SIZE / 4096) as u64 {
            return false;
        }
        for i in 0..2 {
            COUNTS[i].store(0, Ordering::Relaxed);
            assert!(self.spawn(pool, if busy { worker } else { counter }, i));
        }
        true
    }
    pub unsafe fn test(&mut self, pool: &mut Pool<'_>) {
        let free = pool.available();
        for i in 0..SLOTS {
            assert!(self.spawn(pool, probe, i));
        }
        assert!(!self.spawn(pool, probe, SLOTS));
        // The boot test runs before IRQs are enabled.
        unsafe {
            super::interrupts::test_guard(Stacks::bottom(0) as u64 - super::frames::PAGE);
        }
        for _ in 0..32 {
            assert!(self.round(pool));
        }
        assert!(!self.round(pool));
        assert_eq!(self.active(), 0);
        assert_eq!(self.completed, SLOTS);
        assert_eq!(pool.available(), free);
        self.completed = 0;
        self.switches = 0;
        crate::debug::write_str(
            "Xinyi x64: guarded tasks, 128 yields and stack cleanup verified\n",
        );
    }
}

static TURN: AtomicUsize = AtomicUsize::new(0);
extern "sysv64" fn probe(ctx: &mut Context, id: usize) {
    let mut local = [id as u64; 32];
    let p = local.as_mut_ptr();
    let base = Stacks::bottom(id);
    assert!((base..base + STACK_SIZE).contains(&(p as usize)));
    // Give every task a distinct x87 rounding mode, then verify the switch
    // restores it, even when another task has run with a different mode.
    let mut control = 0u16;
    unsafe {
        asm!("fnstcw [{}]",in(reg)&mut control,options(nostack));
    }
    let mode = (control & !0xc00) | ((id as u16) << 10);
    unsafe {
        asm!("fldcw [{}]",in(reg)&mode,options(nostack));
    }
    for n in 0..32 {
        assert_eq!(TURN.fetch_add(1, Ordering::Relaxed), n * SLOTS + id);
        unsafe {
            p.add(n).write_volatile((n + id) as u64);
        }
        ctx.sleep(0);
        let mut actual = 0u16;
        unsafe {
            asm!("fnstcw [{}]",in(reg)&mut actual,options(nostack));
        }
        assert_eq!(actual, mode);
        assert_eq!(unsafe { p.add(n).read_volatile() }, (n + id) as u64);
    }
    unsafe {
        asm!("fldcw [{}]",in(reg)&control,options(nostack));
    }
}
static COUNTS: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];
pub fn counts() -> [usize; 2] {
    core::array::from_fn(|i| COUNTS[i].load(Ordering::Relaxed))
}
extern "sysv64" fn counter(ctx: &mut Context, id: usize) {
    for _ in 0..20 {
        ctx.sleep(15 * (id as u32 + 1));
        COUNTS[id].fetch_add(1, Ordering::Relaxed);
    }
    crate::debug::write_fmt(format_args!("Xinyi x64: counter {} finished\n", id));
}

// CPU-bound workload. Neither worker yields or sleeps. A heap allocation
// lives across each time slice and is checked before the task exits.
extern "sysv64" fn worker(_ctx: &mut Context, id: usize) {
    let start = ticks();
    let mut data = super::alloc::vec![id as u8;4096];
    while ticks().wrapping_sub(start) < 400 {
        let elapsed = ticks().wrapping_sub(start);
        COUNTS[id].store((elapsed / 20).min(19) as usize, Ordering::Relaxed);
        for byte in &mut data {
            *byte = byte.wrapping_add(1);
        }
        core::hint::black_box(&data);
    }
    assert!(data.iter().all(|&b| b == data[0]));
    COUNTS[id].store(20, Ordering::Relaxed);
}
