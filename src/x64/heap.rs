//! Single-CPU kernel allocator. IRQ paths must stay allocation-free.
use core::{
    alloc::{GlobalAlloc, Layout},
    cell::UnsafeCell,
    ptr,
    sync::atomic::{AtomicBool, Ordering},
};

pub const BASE: usize = 128 << 30;
pub const SIZE: usize = 1024 * 1024;
const UNIT: usize = 16;
const UNITS: usize = SIZE / UNIT;
struct Map {
    bits: [u64; UNITS / 64],
    used: usize,
    ready: bool,
}
impl Map {
    fn mark(&mut self, first: usize, count: usize, busy: bool) {
        for i in first..first + count {
            let mask = 1u64 << (i % 64);
            if busy {
                self.bits[i / 64] |= mask;
            } else {
                self.bits[i / 64] &= !mask;
            }
        }
        if busy {
            self.used += count;
        } else {
            self.used -= count;
        }
    }
    fn reserve(&mut self, layout: Layout) -> Option<usize> {
        let count = layout.size().div_ceil(UNIT);
        if !self.ready || count == 0 || count > UNITS - self.used || layout.align() > BASE {
            return None;
        }
        let step = (layout.align() / UNIT).max(1);
        let mut start = 0;
        while start <= UNITS - count {
            if let Some(i) =
                (start..start + count).find(|&i| self.bits[i / 64] & (1u64 << (i % 64)) != 0)
            {
                start = (i + 1).next_multiple_of(step);
            } else {
                self.mark(start, count, true);
                return Some(BASE + start * UNIT);
            }
        }
        None
    }
}

pub struct Heap {
    locked: AtomicBool,
    map: UnsafeCell<Map>,
}
// All metadata is accessed through with_map, serialized by the spin lock.
unsafe impl Sync for Heap {}
impl Heap {
    pub const fn new() -> Self {
        Self {
            locked: AtomicBool::new(false),
            map: UnsafeCell::new(Map {
                bits: [0; UNITS / 64],
                used: 0,
                ready: false,
            }),
        }
    }
    fn with_map<T>(&self, action: impl FnOnce(&mut Map) -> T) -> T {
        // A preempted lock owner could strand the dispatcher in the spin
        // loop. Preserve the caller's IF, including during early boot.
        #[cfg(target_os = "uefi")]
        let flags: usize;
        #[cfg(target_os = "uefi")]
        unsafe {
            core::arch::asm!("pushfq","cli","pop {}",out(reg)flags);
        }
        while self.locked.swap(true, Ordering::Acquire) {
            core::hint::spin_loop();
        }
        let result = action(unsafe { &mut *self.map.get() });
        self.locked.store(false, Ordering::Release);
        #[cfg(target_os = "uefi")]
        if flags & 0x200 != 0 {
            unsafe {
                core::arch::asm!("sti", options(nostack));
            }
        }
        result
    }
    /// BASE..BASE+SIZE must be mapped exclusively for this allocator.
    pub unsafe fn enable(&self) {
        self.with_map(|map| map.ready = true)
    }
    pub fn used(&self) -> usize {
        self.with_map(|map| map.used * UNIT)
    }
}

unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        self.with_map(|map| map.reserve(layout))
            .map_or(ptr::null_mut(), |addr| addr as *mut u8)
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        self.with_map(|map| {
            map.mark(
                (p as usize - BASE) / UNIT,
                layout.size().div_ceil(UNIT),
                false,
            )
        })
    }
}
