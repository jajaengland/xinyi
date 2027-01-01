//! Desktop accounting. Only the single-CPU dispatcher updates these snapshots.
pub fn percent(part: u64, total: u64) -> u32 {
    if total == 0 {
        return 0;
    }
    (part
        .min(total)
        .saturating_mul(100)
        .saturating_add(total / 2)
        / total)
        .min(100) as u32
}
pub fn occupied(bytes: &[u8], width: usize, first: u32, clusters: u32) -> u32 {
    bytes
        .chunks_exact(width)
        .enumerate()
        .filter(|(i, b)| {
            let id = first + *i as u32;
            (2..clusters + 2).contains(&id)
                && if width == 2 {
                    b[0] != 0 || b[1] != 0
                } else {
                    u32::from_le_bytes([b[0], b[1], b[2], b[3]]) & 0x0fff_ffff != 0
                }
        })
        .count() as u32
}

#[derive(Clone, Copy, Default)]
pub struct Usage {
    pub cpu: u32,
    pub elapsed: u64,
    pub sectors: [u64; 2],
}
impl Usage {
    pub fn sample(&mut self, total: u64) {
        self.cpu = basis_points(self.elapsed, total);
        self.elapsed = 0;
    }
    pub fn io(&mut self, counts: [u32; 2]) {
        for (value, count) in self.sectors.iter_mut().zip(counts) {
            *value = value.saturating_add(u64::from(count));
        }
    }
}
#[cfg(not(test))]
pub fn stamp() -> u64 {
    crate::graphics_timing::stamp().unwrap_or_else(|| crate::interrupts::timer_ticks() as u64)
}

#[derive(Clone, Copy)]
pub enum Storage {
    Missing,
    Scanning(u32),
    Ready(u64, u64),
    Error,
}
#[cfg(not(test))]
struct Scan {
    epoch: u32,
    offset: u32,
    used: u32,
    done: Option<u32>,
    value: Storage,
    buffer: [u8; 8192],
}
#[cfg(not(test))]
static mut SCAN: Scan = Scan {
    epoch: 0,
    offset: 0,
    used: 0,
    done: None,
    value: Storage::Missing,
    buffer: [0; 8192],
};
#[cfg(not(test))]
pub fn storage() -> Storage {
    unsafe { (*core::ptr::addr_of!(SCAN)).value }
}
#[cfg(not(test))]
pub fn refresh() {
    let scan = unsafe { &mut *core::ptr::addr_of_mut!(SCAN) };
    scan.done = None;
    scan.offset = 0;
    scan.used = 0;
    scan.value = Storage::Scanning(0);
}
// Read at most one bounded batch per pump, never from paint or an IRQ.
// Skip the first two reserved FAT entries and padding after the last cluster.
#[cfg(not(test))]
pub fn advance() {
    if crate::disk_io::busy() {
        return;
    }
    let epoch = crate::diskfs::volume_epoch();
    let now = crate::interrupts::uptime_seconds();
    let scan = unsafe { &mut *core::ptr::addr_of_mut!(SCAN) };
    let Some((device, first, clusters, spc, width)) = crate::diskfs::allocation_table() else {
        scan.value = Storage::Missing;
        scan.done = None;
        scan.offset = 0;
        scan.used = 0;
        return;
    };
    if epoch != scan.epoch {
        scan.epoch = epoch;
        scan.done = None;
        scan.offset = 0;
        scan.used = 0;
        scan.value = Storage::Scanning(0);
    }
    if let Some(done) = scan.done {
        if now.wrapping_sub(done) < 15 {
            return;
        }
        scan.offset = 0;
        scan.used = 0;
        scan.done = None;
    }
    let per = 512 / width as u32;
    let sectors = (clusters + 2).div_ceil(per);
    let n = (sectors - scan.offset).min((scan.buffer.len() / 512) as u32);
    let buf = &mut scan.buffer[..n as usize * 512];
    if !device.read_blocks(first + scan.offset, buf) {
        scan.value = Storage::Error;
        scan.done = Some(now);
        return;
    }
    scan.used += occupied(buf, width, scan.offset * per, clusters);
    scan.offset += n;
    if scan.offset == sectors {
        let unit = spc as u64 * 512;
        scan.value = Storage::Ready(scan.used as u64 * unit, clusters as u64 * unit);
        scan.done = Some(now);
        crate::debug::write_fmt(format_args!(
            "Monitor: A used={} total={}\n",
            scan.used as u64 * unit,
            clusters as u64 * unit
        ));
    } else if !matches!(scan.value, Storage::Ready(..)) {
        scan.value = Storage::Scanning(percent(scan.offset as u64, sectors as u64));
    }
}
pub fn basis_points(part: u64, total: u64) -> u32 {
    if total == 0 {
        return 0;
    }
    (part
        .min(total)
        .saturating_mul(10000)
        .saturating_add(total / 2)
        / total)
        .min(10000) as u32
}

#[cfg(not(test))]
pub use runtime::*;
#[cfg(not(test))]
mod runtime {
    use super::{basis_points, storage, Storage};
    use crate::{
        interrupts,
        monitor_protocol::{Row, Sample, Snapshot, HISTORY},
        multitask, phys,
    };
    struct Metrics {
        quiet: bool,
        samples: u32,
        history: [Sample; HISTORY],
        sectors: [u64; 2],
        request: Option<u32>,
    }
    const EMPTY: Metrics = Metrics {
        quiet: false,
        samples: 0,
        history: [Sample {
            cpu_bp: 0,
            ram_kib: 0,
            read_bps: 0,
            write_bps: 0,
            idle: 0,
        }; HISTORY],
        sectors: [0; 2],
        request: None,
    };
    static mut METRICS: Metrics = EMPTY;
    pub fn reset() {
        unsafe {
            METRICS = EMPTY;
        }
    }
    pub fn activity() {
        unsafe {
            (*core::ptr::addr_of_mut!(METRICS)).quiet = false;
        }
    }
    fn ram() -> (u32, u32) {
        let total = phys::usable_frames() * 4;
        (total, total.saturating_sub(phys::stats().free_frames * 4))
    }
    pub fn record_io(sectors: [u32; 2]) {
        unsafe {
            for (sum, n) in (*core::ptr::addr_of_mut!(METRICS))
                .sectors
                .iter_mut()
                .zip(sectors)
            {
                *sum += n as u64;
            }
        }
    }
    pub fn sample(span: u64, idle: u64, elapsed: u32, jobs: u32) {
        let m = unsafe { &mut *core::ptr::addr_of_mut!(METRICS) };
        let [read_bps, write_bps] = m
            .sectors
            .map(|n| (n * 51200 / elapsed as u64).min(u32::MAX as u64) as u32);
        m.sectors = [0; 2];
        m.history.copy_within(1.., 0);
        m.history[HISTORY - 1] = Sample {
            cpu_bp: basis_points(span.saturating_sub(idle), span),
            ram_kib: ram().1,
            read_bps,
            write_bps,
            idle: u32::from(m.quiet && jobs == 0 && m.request.is_none()),
        };
        m.quiet = true;
        m.samples = (m.samples + 1).min(HISTORY as u32);
    }
    pub fn poll() {
        let m = unsafe { &mut *core::ptr::addr_of_mut!(METRICS) };
        if let Some(last) = m.request {
            if interrupts::timer_ticks().wrapping_sub(last) > 250 {
                m.request = None;
            } else {
                super::advance();
            }
        }
    }
    pub fn query(cs: u32, op: u32, arg: u32, len: u32) -> u32 {
        if crate::usermode::active_image(cs).is_none() || !crate::multi_window::desktop_mode() {
            return (-16i32) as u32;
        }
        if op == 1 && len == 0 && arg != 0 && arg != crate::usermode::getpid() {
            return match multitask::request_kill(arg) {
                Ok(()) => 0,
                Err(_) => (-3i32) as u32,
            };
        }
        if op != 0 || len as usize != core::mem::size_of::<Snapshot>() {
            return (-22i32) as u32;
        }
        if !crate::user_memory::writable(arg, len) {
            return (-14i32) as u32;
        }
        let mut s = Snapshot::empty();
        let m = unsafe { &mut *core::ptr::addr_of_mut!(METRICS) };
        s.ticks = interrupts::timer_ticks();
        s.samples = m.samples;
        s.history = m.history;
        if m.request.is_none() {
            super::refresh();
            if let Some((n, cpu, ram)) = s.idle() {
                crate::debug::write_fmt(format_args!(
                    "Monitor: idle samples={} cpu_bp={} ram_kib={}\n",
                    n, cpu, ram
                ));
            }
        }
        m.request = Some(s.ticks);
        (s.total_kib, s.used_kib) = ram();
        match storage() {
            Storage::Missing => (),
            Storage::Error => s.disk_state = 1,
            Storage::Scanning(p) => s.disk_state = 100 + p,
            Storage::Ready(used, total) => {
                s.disk_state = 2;
                s.used_sectors = (used / 512) as u32;
                s.total_sectors = (total / 512) as u32;
            }
        }
        for (r, p) in s
            .rows
            .iter_mut()
            .zip(multitask::processes().iter().flatten())
        {
            *r = Row {
                sectors: p.usage.sectors,
                name: p.name,
                pid: p.pid,
                cpu_bp: p.usage.cpu,
                private_kib: p.memory_kib,
                surface_kib: p.surface_kib,
                state: [0; 8],
            };
            let label = p.state_label().as_bytes();
            r.state[..label.len()].copy_from_slice(label);
            s.count += 1;
        }
        unsafe {
            core::ptr::write_unaligned(arg as *mut Snapshot, s);
        }
        0
    }
}
