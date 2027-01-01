//! i686 Monitor ABI. All fields are integers, with no pointers or implicit padding.
pub const HISTORY: usize = 60;
pub const LIMIT: usize = 12;
#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct Sample {
    pub cpu_bp: u32,
    pub ram_kib: u32,
    pub read_bps: u32,
    pub write_bps: u32,
    pub idle: u32,
}
#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct Row {
    pub sectors: [u64; 2],
    pub name: [u8; 8],
    pub pid: u32,
    pub cpu_bp: u32,
    pub private_kib: u32,
    pub surface_kib: u32,
    pub state: [u8; 8],
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Snapshot {
    pub ticks: u32,
    pub total_kib: u32,
    pub used_kib: u32,
    pub count: u32,
    pub disk_state: u32,
    pub used_sectors: u32,
    pub total_sectors: u32,
    pub samples: u32,
    pub history: [Sample; HISTORY],
    pub rows: [Row; LIMIT],
}
impl Snapshot {
    pub fn empty() -> Self {
        unsafe { core::mem::zeroed() }
    }
    pub fn idle(&self) -> Option<(u32, u32, u32)> {
        let (mut n, mut cpu, mut ram) = (0, 0, 0u64);
        for s in self
            .history
            .iter()
            .rev()
            .take(self.samples as usize)
            .filter(|s| s.idle == 1)
            .take(10)
        {
            n += 1;
            cpu += s.cpu_bp;
            ram += s.ram_kib as u64;
        }
        (n != 0).then(|| (n, cpu / n, (ram / n as u64) as u32))
    }
}
const _: () = assert!(core::mem::size_of::<Snapshot>() == 1808);
