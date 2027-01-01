use super::frames::{Frames, LIMIT, PAGE};
use core::{arch::asm, ptr};

use super::heap;
const NX: u64 = 1 << 63;
const RW: u64 = 3;
const RO: u64 = 1;

// The linker supplies __ImageBase for this resident PE32+ image. Apply
// section permissions at 4 KiB granularity instead of trusting EFI mappings.
struct Image {
    base: u64,
    end: u64,
    sections: u64,
    count: u64,
}
impl Image {
    unsafe fn current() -> Self {
        extern "C" {
            static __ImageBase: u8;
        }
        let base = ptr::addr_of!(__ImageBase) as u64;
        let nt = base + read32(base + 60) as u64;
        assert_eq!(read32(nt), 0x4550);
        let count = (read32(nt + 4) >> 16) as u64;
        let sections = nt + 24 + (read32(nt + 20) & 65535) as u64;
        let end = base + read32(nt + 24 + 56) as u64;
        assert!(base % PAGE == 0 && end > base && end <= LIMIT && sections + count * 40 <= end);
        Self {
            base,
            end,
            sections,
            count,
        }
    }
    unsafe fn flags(&self, addr: u64) -> u64 {
        if !(self.base..self.end).contains(&addr) {
            return RW | NX;
        }
        for i in 0..self.count {
            let section = self.sections + i * 40;
            let start = self.base + read32(section + 12) as u64;
            let size = read32(section + 8) as u64;
            if (start..start + size).contains(&addr) {
                let flags = read32(section + 36);
                assert_eq!(start % PAGE, 0);
                return match (flags & 0x20000000 != 0, flags & 0x80000000 != 0) {
                    (true, false) => RO,
                    (false, true) => RW | NX,
                    (false, false) => RO | NX,
                    _ => panic!("writable executable PE section"),
                };
            }
        }
        RO | NX
    }
}
unsafe fn read32(addr: u64) -> u32 {
    (addr as *const u32).read_unaligned()
}

unsafe fn table(frames: &mut Frames<'_>) -> *mut u64 {
    let p = frames.take().expect("no physical frames for paging") as *mut u64;
    ptr::write_bytes(p, 0, 512);
    p
}

// Early supervisor-only identity map. Keep the loader's code, firmware map,
// stack and PCI framebuffer reachable while replacing the firmware CR3.
pub unsafe fn install(frames: &mut Frames<'_>, guard: u64) -> (u64, u64, Stacks) {
    let image = Image::current();
    assert!(
        core::arch::x86_64::__cpuid(0x80000001).edx & (1 << 20) != 0,
        "NX required"
    );
    // Enable EFER.NXE and enforce read-only mappings for supervisor writes.
    asm!("rdmsr","or eax, 0x800","wrmsr",in("ecx")0xc0000080u32,out("eax") _,out("edx") _);
    let mut cr4: u64;
    asm!("mov {}, cr4",out(reg) cr4);
    assert_eq!(cr4 & (1 << 12), 0, "five-level firmware paging unsupported");
    let mut sp: u64;
    asm!("mov {}, rsp",out(reg) sp);
    let high = frames.top.max(1 << 32).max(sp + 65536).max(image.end);
    assert!(high <= LIMIT && guard % PAGE == 0);
    let root = table(frames);
    let pdpt = table(frames);
    root.write(pdpt as u64 | 3);
    for g in 0..high.div_ceil(1 << 30) {
        let dir = table(frames);
        pdpt.add(g as usize).write(dir as u64 | 3);
        for i in 0..512 {
            let base = (g << 30) + (i << 21);
            if base == 0
                || guard >> 21 == base >> 21
                || (base < image.end && base + (1 << 21) > image.base)
            {
                let leaf = table(frames);
                dir.add(i as usize).write(leaf as u64 | 3);
                for j in 0..512 {
                    let addr = base + j * PAGE;
                    if addr != 0 && addr != guard {
                        leaf.add(j as usize).write(addr | image.flags(addr));
                    }
                }
            } else {
                dir.add(i as usize).write(base | 0x83 | NX);
            }
        }
    }
    // A separate virtual range allows non-contiguous backing frames. Leave
    // the surrounding pages unmapped to catch heap boundary overruns.
    let heap_dir = table(frames);
    let heap_leaf = table(frames);
    pdpt.add(heap::BASE >> 30).write(heap_dir as u64 | RW);
    heap_dir.write(heap_leaf as u64 | RW);
    let tables = frames.used;
    for i in 0..heap::SIZE / PAGE as usize {
        let page = frames.take().expect("heap backing");
        heap_leaf.add(i).write(page | RW | NX);
    }
    let mut active: u64;
    // Drop any inherited global translations too.
    asm!("mov cr4, {temporary}","mov cr3, {root}","mov cr4, {saved}","mov {active}, cr3",
        temporary=in(reg) cr4 & !(1<<7),root=in(reg) root,saved=in(reg) cr4,active=out(reg) active);
    assert_eq!(active, root as u64);
    asm!("mov rax, cr0","or rax, 0x10000","mov cr0, rax",out("rax") _);
    verify(root, guard);
    ptr::write_bytes(heap::BASE as *mut u8, 0, heap::SIZE);
    (active, tables, Stacks { leaf: heap_leaf })
}

unsafe fn flags(root: *mut u64, addr: u64) -> u64 {
    let mut table = root;
    for shift in [39, 30, 21, 12] {
        let entry = table.add(((addr >> shift) & 511) as usize).read_volatile();
        if entry & 1 == 0 || shift == 12 || entry & 128 != 0 {
            return entry & (NX | 7);
        }
        table = (entry & 0x000f_ffff_ffff_f000) as *mut u64;
    }
    unreachable!()
}

unsafe fn verify(root: *mut u64, guard: u64) {
    let mut cr0: u64;
    asm!("mov {}, cr0",out(reg)cr0);
    assert_ne!(cr0 & (1 << 16), 0);
    for addr in [
        0,
        guard,
        heap::BASE as u64 - PAGE,
        (heap::BASE + heap::SIZE) as u64,
    ] {
        assert_eq!(flags(root, addr), 0);
    }
    assert_eq!(flags(root, install as *const () as u64), RO);
    for addr in [
        guard + PAGE,
        root as u64,
        heap::BASE as u64,
        (heap::BASE + heap::SIZE - 1) as u64,
    ] {
        assert_eq!(flags(root, addr), RW | NX);
    }
}

// The unused half of the heap's leaf table holds four independent stacks.
// Keep one unmapped page on each side, including between adjacent slots.
pub const SLOTS: usize = 4;
const STACK_PAGES: usize = 16;
pub const STACK_SIZE: usize = STACK_PAGES * PAGE as usize;
pub struct Stacks {
    leaf: *mut u64,
}

impl Stacks {
    fn first(slot: usize) -> usize {
        assert!(slot < SLOTS);
        heap::SIZE / PAGE as usize + 1 + slot * (STACK_PAGES + 1)
    }
    pub fn bottom(slot: usize) -> usize {
        heap::BASE + Self::first(slot) * PAGE as usize
    }

    // Single boot CPU only. Neither IRQ path modifies the page tables.
    unsafe fn update(&self, index: usize, value: u64) {
        self.leaf.add(index).write_volatile(value);
        let address = heap::BASE + index * PAGE as usize;
        asm!("invlpg [{}]",in(reg)address,options(nostack));
    }
    pub fn map(&mut self, slot: usize, pool: &mut super::frames::Pool<'_>) -> bool {
        let first = Self::first(slot);
        if pool.available() < STACK_PAGES as u64 {
            return false;
        }
        unsafe {
            for i in first - 1..=first + STACK_PAGES {
                assert_eq!(self.leaf.add(i).read_volatile(), 0);
            }
            for i in first..first + STACK_PAGES {
                let frame = pool.take().expect("stack frame accounting");
                ptr::write_bytes(frame as *mut u8, 0, PAGE as usize);
                self.update(i, frame | RW | NX);
            }
        }
        true
    }
    // The caller must have switched back to the dispatcher stack.
    pub unsafe fn unmap(&mut self, slot: usize, pool: &mut super::frames::Pool<'_>) {
        let first = Self::first(slot);
        for i in first..first + STACK_PAGES {
            let entry = self.leaf.add(i).read_volatile();
            assert_eq!(entry & (NX | 7), NX | RW);
            self.update(i, 0);
            assert!(pool.release(entry & 0x000f_ffff_ffff_f000));
        }
    }
}
