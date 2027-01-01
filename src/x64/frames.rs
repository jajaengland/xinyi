// Early physical frames come only from UEFI conventional memory. The
// allocator is monotonic: all its allocations live for the life of the kernel.
pub const PAGE: u64 = 4096;
pub const LIMIT: u64 = 64 << 30;
const LOW: u64 = 1 << 20;

pub struct Frames<'a> {
    map: &'a [u8],
    stride: usize,
    next: u64,
    floor: u64,
    pub total: u64,
    pub top: u64,
    pub used: u64,
}

fn range(d: &[u8]) -> Option<(u64, u64)> {
    if d[..4] != 7u32.to_le_bytes() {
        return None;
    }
    let start = u64::from_le_bytes(d[8..16].try_into().ok()?);
    let count = u64::from_le_bytes(d[24..32].try_into().ok()?);
    if start % PAGE != 0 {
        return None;
    }
    let end = start.checked_add(count.checked_mul(PAGE)?)?.min(LIMIT);
    (end > start.max(LOW)).then_some((start.max(LOW), end))
}

impl<'a> Frames<'a> {
    pub fn new(map: &'a [u8], stride: usize) -> Option<Self> {
        if stride < 40 || map.len() % stride != 0 {
            return None;
        }
        let mut frames = Self {
            map,
            stride,
            next: LIMIT,
            floor: LIMIT,
            total: 0,
            top: 0,
            used: 0,
        };
        let mut ceiling = LIMIT;
        while let Some((start, end)) = frames.below(ceiling) {
            frames.total += (end - start) / PAGE;
            frames.top = frames.top.max(end);
            ceiling = start;
        }
        (frames.total != 0).then_some(frames)
    }

    // Use the same descending walk for counting and allocation. Firmware
    // may return ranges in any order. Clip overlaps at the previous floor.
    fn below(&self, ceiling: u64) -> Option<(u64, u64)> {
        self.map
            .chunks_exact(self.stride)
            .filter_map(range)
            .filter(|&(start, _)| start < ceiling)
            .map(|(start, end)| (start, end.min(ceiling)))
            .max_by_key(|&(_, end)| end)
    }

    pub fn take(&mut self) -> Option<u64> {
        if self.next == self.floor {
            (self.floor, self.next) = self.below(self.next)?;
        }
        self.next -= PAGE;
        self.used += 1;
        Some(self.next)
    }
}
// Runtime frame recycling. The bootstrap allocator retains all frames used for
// page tables and heap backing. Only later allocations can be returned.
pub struct Pool<'a> {
    frames: Frames<'a>,
    ceiling: u64,
    returned: &'a mut [u64],
    highest: Option<usize>,
}

impl<'a> Frames<'a> {
    pub fn into_pool(self, bits: &'a mut [u64]) -> Pool<'a> {
        let count = self.top.div_ceil(PAGE * 64) as usize;
        bits[..count].fill(0);
        Pool {
            ceiling: self.next,
            frames: self,
            returned: &mut bits[..count],
            highest: None,
        }
    }
}

impl Pool<'_> {
    pub fn available(&self) -> u64 {
        self.frames.total - self.frames.used
    }

    pub fn take(&mut self) -> Option<u64> {
        let Some(i) = self.highest else {
            return self.frames.take();
        };
        let word = &mut self.returned[i];
        let bit = 63 - word.leading_zeros();
        *word &= !(1u64 << bit);
        if *word == 0 {
            self.highest = self.returned[..i].iter().rposition(|&w| w != 0);
        }
        self.frames.used += 1;
        Some((i as u64 * 64 + bit as u64) * PAGE)
    }

    /// Caller must detach all mappings and users of the frame before release.
    pub fn release(&mut self, address: u64) -> bool {
        if address % PAGE != 0
            || address >= self.ceiling
            || address < self.frames.next
            || !self
                .frames
                .map
                .chunks_exact(self.frames.stride)
                .filter_map(range)
                .any(|(start, end)| (start..end).contains(&address))
        {
            return false;
        }
        let page = address / PAGE;
        let i = (page / 64) as usize;
        let bit = 1u64 << (page % 64);
        if self.returned[i] & bit != 0 {
            return false;
        }
        self.returned[i] |= bit;
        self.highest = Some(i.max(self.highest.unwrap_or(0)));
        self.frames.used -= 1;
        true
    }
}
