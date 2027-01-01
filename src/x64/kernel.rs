extern crate alloc;
mod frames;
mod heap;
#[global_allocator]
static HEAP: heap::Heap = heap::Heap::new();
static mut RETURNED: [u64; (frames::LIMIT / frames::PAGE / 64) as usize] =
    [0; (frames::LIMIT / frames::PAGE / 64) as usize];
mod interrupts;
mod paging;
mod tasks;
use crate::{debug, ui_font};
use core::{
    arch::asm,
    fmt::{self, Write},
};

pub struct BootInfo {
    pub guard: u64,
    pub video: [u32; 5],
    pub bytes: &'static [u8],
    pub stride: usize,
}

struct Console {
    video: [u32; 5],
    col: u32,
    row: u32,
    ink: u32,
}
const BG: u32 = 0x17283b;
const TEXT: u32 = 0xd6e2ee;
const ACCENT: u32 = 0x8bd1cf;

impl Console {
    fn pixel(&self, x: u32, y: u32, color: u32) {
        let [base, w, h, pitch, format] = self.video;
        if x >= w || y >= h {
            return;
        }
        let rgb = if format == 0 {
            color.swap_bytes() >> 8
        } else {
            color
        };
        // GOP selection validated the pitch, alignment and complete framebuffer range.
        unsafe { ((base + y * pitch + x * 4) as *mut u32).write_volatile(rgb) }
    }
    fn clear(&mut self) {
        for y in 0..self.video[2] {
            for x in 0..self.video[1] {
                self.pixel(x, y, BG)
            }
        }
        self.col = 0;
        self.row = 0;
    }
    fn glyph(&self, b: u8) {
        for y in 0..16 {
            let bits = ui_font::FONT[b as usize * 16 + y as usize];
            for x in 0..8 {
                self.pixel(
                    24 + self.col * 8 + x,
                    24 + self.row * 18 + y,
                    if bits & (128 >> x) != 0 { self.ink } else { BG },
                );
            }
        }
    }
    fn newline(&mut self) {
        self.col = 0;
        self.row += 1;
        if self.row >= (self.video[2] - 48) / 18 {
            self.clear()
        }
    }
}
impl Write for Console {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        debug::write_str(s);
        for b in s.bytes() {
            if b == b'\n' {
                self.newline();
                continue;
            }
            self.glyph(b);
            self.col += 1;
            if self.col >= (self.video[1] - 48) / 8 {
                self.newline()
            }
        }
        Ok(())
    }
}

pub extern "sysv64" fn start(info: &'static BootInfo) -> ! {
    debug::write_str("Xinyi x64: boot services exited\n");
    let mut frames =
        frames::Frames::new(info.bytes, info.stride).expect("missing conventional RAM");
    unsafe {
        interrupts::install();
    }
    let (root, tables, stacks) = unsafe { paging::install(&mut frames, info.guard) };
    debug::write_fmt(format_args!("Xinyi x64: kernel CR3={:#x}\n", root));
    unsafe {
        interrupts::test_guard(info.guard);
    }
    let pages = frames.total;
    unsafe {
        HEAP.enable();
    }
    let mut pool = frames.into_pool(unsafe { &mut *core::ptr::addr_of_mut!(RETURNED) });
    let free = pool.available();
    let frame = pool.take().expect("frame self test");
    assert!(pool.release(frame));
    assert_eq!(pool.take(), Some(frame));
    assert!(pool.release(frame));
    assert_eq!(free, pool.available());
    let mut probe = alloc::vec![0u8;heap::SIZE];
    unsafe {
        probe.as_mut_ptr().add(heap::SIZE - 1).write_volatile(42);
    }
    assert_eq!(probe[heap::SIZE - 1], 42);
    drop(probe);
    assert_eq!(HEAP.used(), 0);
    debug::write_str("Xinyi x64: frame reuse, heap and page permissions verified\n");
    let mut scheduler = tasks::Scheduler::new(stacks);
    unsafe {
        scheduler.test(&mut pool);
    }
    let keyboard_ready = unsafe { interrupts::start_irqs() };
    let mut c = Console {
        video: info.video,
        col: 0,
        row: 0,
        ink: ACCENT,
    };
    c.clear();
    writeln!(c, "Xinyi   /   x86-64   /   UEFI").unwrap();
    c.ink = TEXT;
    writeln!(
        c,
        "Native 64-bit kernel  |  {} MiB conventional RAM  |  {}x{}\n",
        pages / 256,
        info.video[1],
        info.video[2]
    )
    .unwrap();
    writeln!(
        c,
        "Kernel paging and exception handlers online. Type help for commands."
    )
    .unwrap();
    if !keyboard_ready {
        writeln!(c, "PS/2 controller unavailable. Console input disabled.").unwrap();
        loop {
            unsafe { asm!("hlt", options(nostack)) }
        }
    }
    let mut history = alloc::collections::VecDeque::<alloc::vec::Vec<u8>>::with_capacity(16);
    loop {
        c.ink = ACCENT;
        write!(c, "xinyi64> ").unwrap();
        c.ink = TEXT;
        let mut index = history.len();
        let mut line = [0; 64];
        let mut len = 0;
        let mut cursor: usize = 0;
        let start_col = c.col;
        let mut drawn = 0;
        loop {
            use crate::keyboard::Key;
            // The fixed 64-byte line fits the minimum GOP mode on one row.
            for i in 0..=len.max(drawn) {
                c.col = start_col + i as u32;
                c.glyph(if i < len { line[i] } else { b' ' });
            }
            drawn = len;
            c.col = start_col + cursor as u32;
            for x in 0..8 {
                c.pixel(24 + c.col * 8 + x, 24 + c.row * 18 + 15, ACCENT);
            }
            match interrupts::key(|| scheduler.round(&mut pool)) {
                Key::Char('\n') => {
                    c.glyph(if cursor < len { line[cursor] } else { b' ' });
                    debug::write_str(core::str::from_utf8(&line[..len]).unwrap());
                    writeln!(c).unwrap();
                    break;
                }
                key @ (Key::ArrowUp | Key::ArrowDown) => {
                    index = if key == Key::ArrowUp {
                        index.saturating_sub(1)
                    } else {
                        (index + 1).min(history.len())
                    };
                    let entry = history.get(index).map_or(&[][..], |v| v.as_slice());
                    len = entry.len();
                    line[..len].copy_from_slice(entry);
                    cursor = len;
                }
                Key::Char('\x1b') => {
                    index = history.len();
                    len = 0;
                    cursor = 0;
                }
                Key::ArrowLeft => cursor = cursor.saturating_sub(1),
                Key::ArrowRight => cursor = (cursor + 1).min(len),
                Key::Special(0x104) => cursor = 0,
                Key::Special(0x105) => cursor = len,
                Key::Special(0x106) if cursor < len => {
                    line.copy_within(cursor + 1..len, cursor);
                    len -= 1;
                }
                Key::Char('\x08') if cursor > 0 => {
                    line.copy_within(cursor..len, cursor - 1);
                    cursor -= 1;
                    len -= 1;
                }
                Key::Char(ch @ ' '..='~') if len < line.len() => {
                    line.copy_within(cursor..len, cursor + 1);
                    line[cursor] = ch as u8;
                    cursor += 1;
                    len += 1;
                }
                _ => (),
            }
        }
        if len > 0 {
            if history.len() == 16 {
                history.pop_front();
            }
            history.push_back(line[..len].to_vec());
        }
        line[..len].make_ascii_lowercase();
        match &line[..len] {
            b"help" => writeln!(
                c,
                "help   uname   memory   heap   display   paging   uptime   keyboard   demo   busy   tasks   clear   halt"
            )
            .unwrap(),
            b"uname" => writeln!(c, "Xinyi x86_64 (UEFI development build)").unwrap(),
            b"memory" => writeln!(
                c,
                "{} conventional pages, {} firmware regions",
                pages,
                info.bytes.len() / info.stride
            )
            .unwrap(),
            b"demo" | b"busy" => {
                let busy=&line[..len]==b"busy";
                let message=if !scheduler.demo(&mut pool,busy) {"A demo is already running or memory is low."}
                    else if busy {"Started two CPU-bound workers. Type tasks to check progress."}
                    else {"Started two counters. Type tasks to check progress."};
                writeln!(c,"{}",message).unwrap();
            }
            b"tasks" => {
                let [a,b]=tasks::counts();
                writeln!(c,"{} active, {} completed, {} dispatches, counters {}/20 and {}/20",scheduler.active(),scheduler.completed,scheduler.switches,a,b).unwrap();
                writeln!(c,"Timer preemptions: {}",scheduler.preemptions).unwrap();
            }
            b"heap" => writeln!(
                c,
                "Heap {} / {} bytes used, {} frames free",
                HEAP.used(),
                heap::SIZE,
                pool.available()
            )
            .unwrap(),
            b"paging" => writeln!(
                c,
                "Kernel CR3 {:#x}, {} page tables, null and stack guards, RX code, NX data",
                root, tables
            )
            .unwrap(),
            b"keyboard" => writeln!(
                c,
                "IRQ1 events: {}, dropped scancodes: {}",
                interrupts::key_irqs(),
                crate::keyboard::dropped_scancodes()
            )
            .unwrap(),
            b"uptime" => writeln!(c, "PIT ticks: {} (100 Hz)", interrupts::ticks()).unwrap(),
            b"display" => writeln!(
                c,
                "GOP {}x{}, {} bytes per row",
                info.video[1], info.video[2], info.video[3]
            )
            .unwrap(),
            b"clear" => c.clear(),
            b"halt" => {
                writeln!(c, "CPU halted.").unwrap();
                loop {
                    unsafe { asm!("cli; hlt", options(nomem, nostack)) }
                }
            }
            b"" => (),
            _ => writeln!(c, "Unknown command. Type help.").unwrap(),
        }
    }
}
