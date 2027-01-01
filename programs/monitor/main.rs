#![no_std]
#![no_main]
#[path = "../../src/monitor_protocol.rs"]
mod protocol;
#[path = "../../sdk/xinyi.rs"]
mod xinyi;
use core::fmt::{self, Write};
use protocol::{Row, Sample, Snapshot, HISTORY};
use xinyi::{
    key,
    window::{self, Draw},
};

const INK: u32 = 0x18394c;
const MUTED: u32 = 0x476171;
const PAPER: u32 = 0xf1f5f7;
const WHITE: u32 = 0xffffff;
const TEAL: u32 = 0x146f71;
const RED: u32 = 0x973f39;
const BASE: u32 = 736;
const HEIGHT: u32 = 480;

struct Text([u8; 96], usize);
impl Write for Text {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let end = self.1 + s.len();
        self.0
            .get_mut(self.1..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(s.as_bytes());
        self.1 = end;
        Ok(())
    }
}
struct Size(u64);
impl fmt::Display for Size {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (n, unit) in [(1u64 << 30, "GiB"), (1 << 20, "MiB"), (1024, "KiB")] {
            if self.0 >= n {
                return write!(f, "{}.{} {}", self.0 / n, self.0 % n * 10 / n, unit);
            }
        }
        write!(f, "{} B", self.0)
    }
}
fn string(b: &[u8]) -> &str {
    core::str::from_utf8(b.split(|&v| v == 0).next().unwrap_or_default()).unwrap_or("?")
}
fn rate(s: &Sample) -> u32 {
    s.read_bps.saturating_add(s.write_bps)
}
fn ram(r: &Row) -> u32 {
    r.private_kib + r.surface_kib
}
fn metric(r: &Row, col: usize) -> u64 {
    match col {
        3 => r.cpu_bp as u64,
        4 => ram(r) as u64,
        5 | 6 => r.sectors[col - 5],
        _ => r.pid as u64,
    }
}
struct App {
    handle: u32,
    w: u32,
    h: u32,
    own: u32,
    selected: u32,
    confirm: bool,
    paused: bool,
    failed: bool,
    sort: usize,
    desc: bool,
    s: Snapshot,
}
impl App {
    fn draw(&self, cmd: &[Draw]) {
        window::draw(self.handle, cmd);
    }
    fn rect(&self, x: u32, y: u32, w: u32, h: u32, color: u32) {
        self.draw(&[Draw::rect(x, y, w, h, color)]);
    }
    fn label(&self, x: u32, y: u32, w: u32, color: u32, args: fmt::Arguments<'_>) {
        let mut t = Text([0; 96], 0);
        let _ = t.write_fmt(args);
        self.draw(&[Draw::label(x, y, w, color, &t.0[..t.1])]);
    }
    fn index(&self) -> Option<usize> {
        self.rows().iter().position(|r| r.pid == self.selected)
    }
    fn rows(&self) -> &[Row] {
        &self.s.rows[..self.s.count as usize]
    }
    fn order(&mut self) {
        let (col, desc) = (self.sort, self.desc);
        self.s.rows[..self.s.count as usize].sort_unstable_by(|a, b| {
            let cmp = match col {
                1 => a.name.cmp(&b.name),
                2 => a.state.cmp(&b.state),
                _ => metric(a, col).cmp(&metric(b, col)),
            };
            (if desc { cmp.reverse() } else { cmp }).then(a.pid.cmp(&b.pid))
        });
    }
    fn refresh(&mut self) -> bool {
        if xinyi::syscall(
            109,
            0,
            &mut self.s as *mut _ as u32,
            core::mem::size_of::<Snapshot>() as u32,
        ) != 0
        {
            return false;
        }
        self.order();
        if self.index().is_none() {
            self.confirm = false;
            self.selected = self.rows().first().map_or(0, |r| r.pid);
        }
        true
    }
    fn step(&self) -> u32 {
        18 + ((self.h - HEIGHT) / 24).min(10)
    }
    fn top(&self) -> u32 {
        self.h - 52 - 12 * self.step()
    }
    fn col(&self, i: usize) -> u32 {
        [14, 89, 204, 307, 396, 513, 619, 724][i] * self.w / BASE
    }
    fn chart(
        &self,
        i: u32,
        title: fmt::Arguments<'_>,
        detail: fmt::Arguments<'_>,
        max: u32,
        value: impl Fn(&Sample) -> u32,
    ) {
        let width = (self.w - 40) / 3;
        let x = 10 + i * (width + 10);
        let h = self.top() - 132;
        let color = [0x60dbb8, 0x81bbff, 0xffc66e][i as usize];
        self.draw(&[
            Draw::rect(x, 36, width, h + 52, WHITE),
            Draw::rect(x + 8, 61, width - 16, h, 0x173548),
        ]);
        self.label(x + 9, 41, width - 16, INK, title);
        self.label(x + 9, 66 + h, width - 16, INK, detail);
        let span = width - 16;
        let mut cmd = [Draw::default(); 16];
        let mut n = 0;
        for k in 1..4 {
            cmd[n] = Draw::rect(x + 8, 61 + h * k / 4, span, 1, 0x335364);
            n += 1;
            cmd[n] = Draw::rect(x + 8 + span * k / 4, 61, 1, h, 0x335364);
            n += 1;
        }
        for j in HISTORY - self.s.samples as usize..HISTORY {
            let v = value(&self.s.history[j]);
            if v == 0 {
                continue;
            }
            let ht = ((v as u64 * h as u64 / max.max(1) as u64) as u32).clamp(1, h);
            let left = j as u32 * span / HISTORY as u32;
            let right = (j as u32 + 1) * span / HISTORY as u32;
            cmd[n] = Draw::rect(x + 8 + left, 61 + h - ht, right - left, ht, color);
            n += 1;
            if n == 16 {
                self.draw(&cmd);
                n = 0;
            }
        }
        if n > 0 {
            self.draw(&cmd[..n]);
        }
    }
    fn paint(&self) {
        let s = &self.s;
        let now = s.history[HISTORY - 1];
        let (w, h, top) = (self.w, self.h, self.top());
        self.draw(&[
            Draw::rect(0, 0, w, h, PAPER),
            Draw::rect(0, 0, w, 30, INK),
            Draw::rect(w - 89, 4, 79, 22, TEAL),
        ]);
        self.label(
            12,
            7,
            300,
            WHITE,
            format_args!(
                "{} {}    /    60-second history",
                s.count,
                if s.count == 1 { "process" } else { "processes" }
            ),
        );
        let t = s.ticks / 100;
        self.label(
            w - 268,
            7,
            175,
            WHITE,
            format_args!("Uptime  {:02}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60),
        );
        self.label(
            w - 76,
            7,
            64,
            WHITE,
            format_args!("{}", if self.paused { "Resume" } else { "Pause" }),
        );
        self.chart(
            0,
            format_args!("CPU   /   100%"),
            format_args!("{}.{:02}% busy", now.cpu_bp / 100, now.cpu_bp % 100),
            10000,
            |v| v.cpu_bp,
        );
        let scale = s
            .history
            .iter()
            .map(|v| v.ram_kib)
            .max()
            .unwrap_or(0)
            .max(s.used_kib)
            .max(1024)
            .next_power_of_two()
            .min(s.total_kib);
        self.chart(
            1,
            format_args!("RAM   /   {} scale", Size(scale as u64 * 1024)),
            format_args!(
                "{} / {}",
                Size(s.used_kib as u64 * 1024),
                Size(s.total_kib as u64 * 1024)
            ),
            scale,
            |v| v.ram_kib,
        );
        let peak = s.history.iter().map(rate).max().unwrap_or(0);
        self.chart(
            2,
            format_args!("Disk I/O   /   read + write"),
            format_args!(
                "{}/s   peak {}/s",
                Size(rate(&now) as u64),
                Size(peak as u64)
            ),
            peak,
            rate,
        );
        let y = top - 39;
        match s.disk_state {
            2 => {
                let used = s.used_sectors as u64;
                let total = s.total_sectors as u64;
                self.label(
                    13,
                    y,
                    375,
                    INK,
                    format_args!(
                        "A:   {}%    {} used    /    {} free",
                        used * 100 / total.max(1),
                        Size(used * 512),
                        Size((total - used) * 512)
                    ),
                );
                self.rect(w / 2 + 14, y + 4, w / 2 - 24, 8, 0xd2dfe6);
                let fill = (used * (w / 2 - 24) as u64 / total.max(1)) as u32;
                if fill > 0 {
                    self.rect(w / 2 + 14, y + 4, fill, 8, 0xb77928);
                }
            }
            0 => self.label(13, y, 360, MUTED, format_args!("No mounted system drive")),
            1 => self.label(13, y, 360, RED, format_args!("Cannot read drive A:")),
            p => self.label(13, y, 360, MUTED, format_args!("Scanning A:  {}%", p - 100)),
        }
        self.rect(8, top - 20, w - 16, 20, 0xd6e3eb);
        for (i, name) in ["PID", "Process", "State", "CPU", "RAM", "Read", "Written"]
            .iter()
            .enumerate()
        {
            let mark = if self.sort != i {
                ""
            } else if self.desc {
                " -"
            } else {
                " +"
            };
            self.label(
                self.col(i),
                top - 18,
                self.col(i + 1) - self.col(i),
                INK,
                format_args!("{}{}", name, mark),
            );
        }
        for (idx, r) in self.rows().iter().enumerate() {
            let y = top + idx as u32 * self.step();
            let active = r.pid == self.selected;
            self.rect(
                8,
                y,
                w - 16,
                self.step(),
                if active {
                    0xc1e8e3
                } else if idx % 2 == 0 {
                    WHITE
                } else {
                    0xe7eff4
                },
            );
            let row = |i: usize, args: fmt::Arguments<'_>| {
                self.label(
                    self.col(i),
                    y + (self.step() - 16) / 2,
                    self.col(i + 1) - self.col(i) - 4,
                    INK,
                    args,
                )
            };
            row(0, format_args!("{}", r.pid));
            row(1, format_args!("{}", string(&r.name)));
            row(2, format_args!("{}", string(&r.state)));
            row(3, format_args!("{}.{:02}%", r.cpu_bp / 100, r.cpu_bp % 100));
            row(4, format_args!("{}", Size(ram(r) as u64 * 1024)));
            for i in 0..2 {
                row(i + 5, format_args!("{}", Size(r.sectors[i] * 512)));
            }
        }
        self.rect(0, h - 52, w, 52, 0xdfe9ef);
        if let Some(i) = self.index() {
            let r = &self.rows()[i];
            self.label(
                13,
                h - 46,
                w - 160,
                INK,
                format_args!(
                    "{}   PID {}      Private {} KiB     Window {} KiB",
                    string(&r.name),
                    r.pid,
                    r.private_kib,
                    r.surface_kib
                ),
            );
            if self.confirm {
                self.label(
                    13,
                    h - 23,
                    w - 154,
                    RED,
                    format_args!(
                        "End this process? Unsaved work may be lost.   Y confirms   Esc cancels"
                    ),
                );
            } else if self.failed {
                self.label(
                    13,
                    h - 23,
                    w - 154,
                    RED,
                    format_args!("Could not end the selected process."),
                );
            } else if let Some((n, bp, kib)) = s.idle() {
                self.label(
                    13,
                    h - 23,
                    w - 154,
                    MUTED,
                    format_args!(
                        "Desktop alone   {}.{:02}% CPU    {} KiB RAM    /    {} idle samples",
                        bp / 100,
                        bp % 100,
                        kib,
                        n
                    ),
                );
            } else {
                self.label(
                    13,
                    h - 23,
                    w - 154,
                    MUTED,
                    format_args!(
                        "Click a heading to sort. Read and written totals are since launch."
                    ),
                );
            }
            if r.pid != self.own {
                self.rect(
                    w - 134,
                    h - 40,
                    121,
                    28,
                    if self.confirm { RED } else { INK },
                );
                self.label(
                    w - 119,
                    h - 34,
                    102,
                    WHITE,
                    format_args!(
                        "{}",
                        if self.confirm {
                            "Confirm end"
                        } else {
                            "End process"
                        }
                    ),
                );
            }
        }
        window::present(self.handle);
    }
    fn end(&mut self) {
        if self.selected == 0 || self.selected == self.own {
            return;
        }
        if self.confirm {
            self.failed = xinyi::syscall(109, 1, self.selected, 0) != 0;
            self.confirm = false;
        } else {
            self.confirm = true;
        }
    }
    fn click(&mut self, x: u32, y: u32) {
        if x >= self.w || y >= self.h {
            return;
        }
        if x >= self.w - 134 && (self.h - 40..self.h - 12).contains(&y) {
            self.end();
            return;
        }
        self.confirm = false;
        self.failed = false;
        if y < 30 && x >= self.w - 89 {
            self.paused = !self.paused;
        }
        let top = self.top();
        if (top - 20..top).contains(&y) {
            if let Some(i) = (0..7).find(|&i| (self.col(i)..self.col(i + 1)).contains(&x)) {
                self.desc = if self.sort == i { !self.desc } else { i >= 3 };
                self.sort = i;
                self.order();
            }
        } else if y >= top && y < self.h - 52 {
            if let Some(r) = self.rows().get(((y - top) / self.step()) as usize) {
                self.selected = r.pid;
            }
        }
    }
}
fn main() -> u32 {
    let handle = window::open_sized(b"Monitor", BASE as u16, HEIGHT as u16);
    if handle < 0 {
        return 1;
    }
    let handle = handle as u32;
    window::resizable(handle, BASE as u16, HEIGHT as u16, 1280, 1024);
    let mut a = App {
        handle,
        w: BASE,
        h: HEIGHT,
        own: xinyi::getpid(),
        selected: 0,
        confirm: false,
        paused: false,
        failed: false,
        sort: 0,
        desc: false,
        s: Snapshot::empty(),
    };
    if !a.refresh() {
        xinyi::gui::report(2, b"Monitor requires the desktop and trusted access.");
        return 1;
    }
    let mut buttons = 0;
    let mut dirty = true;
    loop {
        for _ in 0..32 {
            let mut e = window::Event::default();
            match window::event(handle, &mut e, false) {
                0 => break,
                n if n < 0 => return 1,
                _ => (),
            }
            match e.kind {
                window::CLOSE => return 0,
                window::RESET => {
                    buttons = e.buttons;
                    a.confirm = false;
                }
                window::RESIZE => {
                    if window::resize(handle, e) == 0 {
                        a.w = e.x as u32;
                        a.h = e.y as u32;
                    }
                }
                window::POINTER => {
                    let click = e.buttons & !buttons & 1 != 0;
                    buttons = e.buttons;
                    if !click {
                        continue;
                    }
                    a.click(e.x as u32, e.y as u32);
                }
                window::KEY => {
                    let k = e.code as u16;
                    if a.confirm {
                        match k {
                            89 | 121 => a.end(),
                            27 | 78 | 110 => a.confirm = false,
                            _ => (),
                        }
                    } else {
                        let i = a.index().unwrap_or(0);
                        match k {
                            27 => return 0,
                            32 => a.paused = !a.paused,
                            key::DELETE => a.end(),
                            key::UP | key::DOWN | key::HOME | key::END => {
                                let j = match k {
                                    key::UP => i.saturating_sub(1),
                                    key::DOWN => i + 1,
                                    key::HOME => 0,
                                    _ => a.rows().len().saturating_sub(1),
                                };
                                if let Some(r) = a.rows().get(j) {
                                    a.selected = r.pid;
                                    a.failed = false;
                                }
                            }
                            _ => continue,
                        }
                    }
                }
                _ => continue,
            }
            dirty = true;
        }
        if !a.paused && xinyi::ticks().wrapping_sub(a.s.ticks) >= 100 {
            if !a.refresh() {
                return 1;
            }
            dirty = true;
        }
        if dirty {
            a.paint();
            dirty = false;
        }
        xinyi::sleep_ms(40);
    }
}
