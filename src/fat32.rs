#[path = "fat32_gpt.rs"]
pub(crate) mod gpt;

use crate::{blockdev::BlockDevice, fat16::{Error, Result}, fs_path::Path};

const END: u32 = 0x0fff_fff8;
const MAX_DIRECTORY_ENTRIES: usize = 65_536;

#[derive(Clone, Copy)]
pub(crate) struct Fat32<'a> {
    device: &'a dyn BlockDevice,
    pub start: u32,
    pub gpt: bool,
    fat: u32,
    data: u32,
    spc: u32,
    clusters: u32,
    root: u32,
    fat_stride: u32,
    fat_copies: u32,
    info: [u32; 2],
}

fn word(bytes: &[u8], offset: usize) -> u32 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]]) as u32
}
fn dword(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}
pub(crate) fn sector(device: &dyn BlockDevice, lba: u32) -> Result<[u8; 512]> {
    #[cfg(not(test))]
    if crate::disk_io::load_cancelled() { return Err(Error::Cancelled); }
    let mut bytes = [0; 512];
    if device.read_block(lba, &mut bytes) { Ok(bytes) } else { Err(Error::Io) }
}

impl<'a> Fat32<'a> {
    pub fn new(device: &'a dyn BlockDevice) -> Result<Self> {
        if device.block_size() != 512 { return Err(Error::InvalidVolume); }
        let boot = sector(device, 0)?;
        if crate::fat16::protective_mbr(&boot) { return gpt::open(device); }
        match Self::at(device, 0, device.block_count(), &boot) {
            Err(Error::InvalidVolume) => (),
            result => return result,
        }
        if boot[510..] != [0x55, 0xaa] { return Err(Error::InvalidVolume); }
        for entry in boot[446..510].chunks_exact(16) {
            if !matches!(entry[4], 0x0b | 0x0c) { continue; }
            let (start, size) = (dword(entry, 8), dword(entry, 12));
            if start == 0 || start.checked_add(size).is_none_or(|end| end > device.block_count()) {
                return Err(Error::InvalidVolume);
            }
            return Self::at(device, start, size, &sector(device, start)?);
        }
        Err(Error::InvalidVolume)
    }

    pub(crate) fn at(device: &'a dyn BlockDevice, start: u32, limit: u32, b: &[u8; 512]) -> Result<Self> {
        let (spc, reserved, copies) = (u32::from(b[13]), word(b, 14), u32::from(b[16]));
        let (spf, total, root) = (dword(b, 36), dword(b, 32), dword(b, 44));
        let flags = word(b, 40);
        let active = if flags & 0x80 != 0 { flags & 15 } else { 0 };
        if b[510..] != [0x55, 0xaa] || word(b, 11) != 512 || !spc.is_power_of_two()
            || spc > 128 || reserved == 0 || !(1..=2).contains(&copies) || active >= copies
            || word(b, 17) != 0 || word(b, 19) != 0 || word(b, 22) != 0
            || word(b, 42) != 0 || spf == 0 || total > limit
        {
            return Err(Error::InvalidVolume);
        }
        let overhead = spf.checked_mul(copies).and_then(|n| n.checked_add(reserved)).ok_or(Error::InvalidVolume)?;
        let clusters = total.checked_sub(overhead).ok_or(Error::InvalidVolume)? / spc;
        if !(65_525..=0x0fff_ffee).contains(&clusters) || u64::from(clusters + 2) * 4 > u64::from(spf) * 512 {
            return Err(Error::InvalidVolume);
        }
        let fs = Self { device, start, gpt: false, fat: start + reserved + active * spf,
                        data: start + overhead, spc, clusters, root, fat_stride: spf,
                        fat_copies: if flags & 0x80 == 0 { copies } else { 1 },
                        info: {
                            let primary = word(b, 48);
                            let backup = primary + word(b, 50);
                            [primary, backup].map(|n| if n > 0 && n < reserved { start+n } else { 0 })
                        } };
        let header = sector(device, fs.fat)?;
        if !fs.valid(root) || dword(&header, 0) & 0x0fff_ffff != (0x0fff_ff00 | u32::from(b[21]))
            || dword(&header, 4) & 0x03ff_ffff != 0x03ff_ffff
        {
            return Err(Error::InvalidVolume);
        }
        Ok(fs)
    }

    #[cfg(not(test))]
    pub(crate) fn allocation_table(&self) -> (&'a dyn BlockDevice,u32,u32,u32,usize) {
        (self.device,self.fat,self.clusters,self.spc,4)
    }
    fn valid(&self, cluster: u32) -> bool {
        (2..=self.clusters + 1).contains(&cluster)
    }
    fn next(&self, cluster: u32) -> Result<u32> {
        if !self.valid(cluster) { return Err(Error::Corrupt); }
        let offset = cluster * 4;
        Ok(dword(&sector(self.device, self.fat + offset / 512)?, (offset % 512) as usize) & 0x0fff_ffff)
    }
    fn lba(&self, cluster: u32) -> Result<u32> {
        if !self.valid(cluster) { return Err(Error::Corrupt); }
        Ok(self.data + (cluster - 2) * self.spc)
    }
    fn cluster(entry: &[u8]) -> u32 {
        ((word(entry, 20) & 0xfff) << 16) | word(entry, 26)
    }

    fn entries(&self, mut cluster: u32, mut visitor: impl FnMut(u32, usize, &[u8]) -> bool) -> Result<()> {
        let mut remaining = MAX_DIRECTORY_ENTRIES;
        // Detect a cycle using a checkpoint whose distance doubles on each pass.
        let (mut checkpoint, mut distance, mut span) = (cluster, 0usize, 1usize);
        loop {
            let start = self.lba(cluster)?;
            for lba in start..start + self.spc {
                let bytes = sector(self.device, lba)?;
                for (slot, entry) in bytes.chunks_exact(32).enumerate() {
                    if remaining == 0 { return Err(Error::DirectoryTooLarge); }
                    remaining -= 1;
                    if visitor(lba, slot * 32, entry) || entry[0] == 0 {
                        return Ok(());
                    }
                }
            }
            cluster = self.next(cluster)?;
            if cluster >= END { return Ok(()); }
            if cluster == checkpoint { return Err(Error::Corrupt); }
            distance += 1;
            if distance == span {
                checkpoint = cluster;
                distance = 0;
                span *= 2;
            }
        }
    }

    fn find(&self, directory: u32, name: &[u8; 11]) -> Result<[u8; 32]> {
        let mut found = None;
        self.entries(directory, |_, _, entry| {
            if entry[11] & 8 != 0 || &entry[..11] != name { return false; }
            found = Some(entry.try_into().unwrap());
            true
        })?;
        found.ok_or(Error::NotFound)
    }
    fn walk(&self, names: &[[u8; 11]]) -> Result<u32> {
        let mut cluster = self.root;
        for name in names {
            let entry = self.find(cluster, name)?;
            if entry[11] & 16 == 0 { return Err(Error::NotDirectory); }
            cluster = Self::cluster(&entry);
            if !self.valid(cluster) { return Err(Error::Corrupt); }
        }
        Ok(cluster)
    }
    pub fn is_directory(&self, path: &str) -> Result<()> {
        let path = Path::parse(path, &Path::ROOT)?;
        self.walk(&path.names[..path.depth]).map(|_| ())
    }
    pub fn list_entries(&self, path: &str, mut visit: impl FnMut(&[u8; 11], usize, bool)) -> Result<()> {
        let path = Path::parse(path, &Path::ROOT)?;
        self.entries(self.walk(&path.names[..path.depth])?, |_, _, entry| {
            if entry[0] == 0 || entry[0] == 0xe5 || entry[0] == b'.' || entry[11] & 8 != 0 { return false; }
            visit(entry[..11].try_into().unwrap(), dword(entry, 28) as usize, entry[11] & 16 != 0);
            false
        })
    }
    fn file(&self, path: &str) -> Result<[u8; 32]> {
        let path = Path::parse(path, &Path::ROOT)?;
        let (name, parents) = path.names[..path.depth].split_last().ok_or(Error::InvalidName)?;
        let entry = self.find(self.walk(parents)?, name)?;
        if entry[11] & 16 != 0 { return Err(Error::NotFile); }
        Ok(entry)
    }
    pub fn file_size(&self, path: &str) -> Result<usize> {
        Ok(dword(&self.file(path)?, 28) as usize)
    }
    pub fn read_at(&self, path: &str, offset: u32, output: &mut [u8]) -> Result<usize> {
        self.read(path, offset as usize, output, crate::stream_protocol::MAX_FILE, false)
    }
    fn read_data(&self, start: u32, mut offset: usize, mut output: &mut [u8]) -> Result<()> {
        while !output.is_empty() {
            let lba = start + (offset / 512) as u32;
            let at = offset % 512;
            let count = if at != 0 || output.len() < 512 {
                let data = sector(self.device, lba)?;
                let count = output.len().min(512 - at);
                output[..count].copy_from_slice(&data[at..at+count]);
                count
            } else {
                #[cfg(not(test))]
                if crate::disk_io::load_cancelled() { return Err(Error::Cancelled); }
                let count = (output.len() / 512).min(8) * 512;
                if !self.device.read_blocks(lba, &mut output[..count]) { return Err(Error::Io); }
                count
            };
            offset += count;
            output = &mut output[count..];
        }
        Ok(())
    }

    pub fn read(&self, path: &str, offset: usize, output: &mut [u8], limit: usize, whole: bool) -> Result<usize> {
        let entry = self.file(path)?;
        let size = dword(&entry, 28) as usize;
        if size > limit || (whole && size > output.len()) { return Err(Error::TooLarge); }
        let start = Self::cluster(&entry);
        let cluster_bytes = self.spc as usize * 512;
        let count = size.div_ceil(cluster_bytes);
        let mut cached_lba = None;
        let mut fat = [0; 512];
        let mut next = |cluster| {
            if !self.valid(cluster) { return Err(Error::Corrupt); }
            let lba = self.fat + cluster / 128;
            if cached_lba != Some(lba) {
                fat = sector(self.device, lba)?;
                cached_lba = Some(lba);
            }
            Ok(dword(&fat, (cluster % 128) as usize * 4) & 0x0fff_ffff)
        };
        let mut cluster = start;
        let mut contiguous = true;
        for index in 0..count {
            contiguous &= cluster == start + index as u32;
            cluster = next(cluster)?;
        }
        if (count == 0 && cluster != 0) || (count != 0 && cluster < END) { return Err(Error::Corrupt); }
        let length = output.len().min(size.saturating_sub(offset));
        if length == 0 { return Ok(0); }
        if contiguous {
            self.read_data(self.lba(start)?, offset, &mut output[..length])?;
            return Ok(length);
        }
        cluster = start;
        for _ in 0..offset / cluster_bytes { cluster = next(cluster)?; }
        let mut within = offset % cluster_bytes;
        let mut copied = 0;
        while copied < length {
            let n = (length - copied).min(cluster_bytes - within);
            self.read_data(self.lba(cluster)?, within, &mut output[copied..copied + n])?;
            copied += n;
            within += n;
            if within == cluster_bytes && copied < length {
                cluster = next(cluster)?;
                within = 0;
            }
        }
        Ok(copied)
    }
}

#[derive(Clone, Copy)]
struct Slot {
    lba: u32,
    offset: usize,
    data: [u8; 32],
}

impl Fat32<'_> {
    fn flush(&self) -> Result<()> {
        if self.device.flush() { Ok(()) } else { Err(Error::Io) }
    }

    fn put(&self, lba: u32, bytes: &[u8; 512]) -> Result<()> {
        if self.device.write_block(lba, bytes) { Ok(()) } else { Err(Error::Io) }
    }

    fn store(&self, slot: &Slot) -> Result<()> {
        let mut bytes = sector(self.device, slot.lba)?;
        if bytes[slot.offset] == 0 && slot.offset < 480 {
            bytes[slot.offset + 32] = 0;
        } else if bytes[slot.offset] == 0 {
            let index = slot.lba.checked_sub(self.data).ok_or(Error::Corrupt)?;
            let next = if index % self.spc + 1 < self.spc {
                Some(slot.lba + 1)
            } else {
                let next = self.next(index / self.spc + 2)?;
                if next >= END { None } else { Some(self.lba(next)?) }
            };
            if let Some(lba) = next {
                let mut following = sector(self.device, lba)?;
                if following[0] != 0 {
                    following[0] = 0;
                    self.put(lba, &following)?;
                    self.flush()?;
                }
            }
        }
        bytes[slot.offset..slot.offset + 32].copy_from_slice(&slot.data);
        self.put(slot.lba, &bytes)
    }

    fn set_next(&self, cluster: u32, expected: u32, value: u32) -> Result<()> {
        self.edit_fat_run(cluster, 1, expected, value)
    }

    // A run fits in one FAT sector. Validate every entry in both copies before
    // modifying either copy so allocation never overwrites an in-use cluster.
    fn edit_fat_run(&self, cluster: u32, count: u32, expected: u32, tail: u32) -> Result<()> {
        if count == 0 || !self.valid(cluster)
            || cluster.checked_add(count - 1).is_none_or(|end| !self.valid(end) || end / 128 != cluster / 128)
        { return Err(Error::Corrupt); }
        let offset = (cluster * 4 % 512) as usize;
        let lba = self.fat + cluster * 4 / 512;
        let mut copies = [[0; 512]; 2];
        for copy in 0..self.fat_copies {
            let bytes = sector(self.device, lba + copy * self.fat_stride)?;
            if (0..count as usize).any(|i| dword(&bytes, offset + i * 4) & 0x0fff_ffff != expected) {
                return Err(Error::Corrupt);
            }
            copies[copy as usize] = bytes;
        }
        for copy in 0..self.fat_copies {
            let mut bytes = copies[copy as usize];
            for i in 0..count {
                let at = offset + i as usize * 4;
                let value = if i + 1 == count { tail } else { cluster + i + 1 };
                let word = (dword(&bytes, at) & 0xf000_0000) | value;
                bytes[at..at + 4].copy_from_slice(&word.to_le_bytes());
            }
            if let Err(error) = self.put(lba + copy * self.fat_stride, &bytes) {
                // The failing write may have reached the disk. Restore that copy too.
                for undo in 0..=copy {
                    let _ = self.put(lba + undo * self.fat_stride, &copies[undo as usize]);
                }
                let _ = self.flush();
                return Err(error);
            }
        }
        Ok(())
    }

    fn invalidate_free_count(&self) -> Result<()> {
        for (index, &lba) in self.info.iter().enumerate() {
            if lba == 0 || (index == 1 && lba == self.info[0]) { continue; }
            let mut bytes = sector(self.device, lba)?;
            if dword(&bytes, 0) == 0x4161_5252 && dword(&bytes, 484) == 0x6141_7272
                && dword(&bytes, 508) == 0xaa55_0000 && bytes[488..496] != [0xff; 8]
            {
                bytes[488..496].fill(0xff);
                self.put(lba, &bytes)?;
            }
        }
        self.flush()
    }

    fn parent_for_write(&self, path: &str) -> Result<(u32, [u8; 11])> {
        if self.gpt { return Err(Error::ReadOnly); }
        let path = Path::parse(path, &Path::ROOT)?;
        let (name, parents) = path.names[..path.depth].split_last().ok_or(Error::InvalidName)?;
        let mut directory = self.root;
        for parent in parents {
            let entry = self.find(directory, parent)?;
            if entry[11] & 16 == 0 { return Err(Error::NotDirectory); }
            if entry[11] & 1 != 0 { return Err(Error::ReadOnly); }
            directory = Self::cluster(&entry);
        }
        Ok((directory, *name))
    }

    fn slots(&self, directory: u32, name: &[u8; 11]) -> Result<(Option<Slot>, Option<Slot>)> {
        let (mut found, mut vacant, mut lfn) = (None, None, false);
        let mut protected = false;
        self.entries(directory, |lba, offset, entry| {
            let slot = Slot { lba, offset, data: entry.try_into().unwrap() };
            if entry[0] == 0 || entry[0] == 0xe5 {
                // Avoid reusing a free slot behind an orphaned long-name entry.
                if !lfn && vacant.is_none() { vacant = Some(slot); }
            } else if entry[11] & 8 == 0 && &entry[..11] == name {
                protected = lfn || entry[11] & 1 != 0;
                found = Some(slot);
                return true;
            }
            lfn = entry[0] != 0xe5 && entry[11] == 15;
            false
        })?;
        if protected { return Err(Error::ReadOnly); }
        Ok((found, vacant))
    }

    fn vacant_slot(&self, directory: u32, vacant: Option<Slot>) -> Result<Slot> {
        if let Some(slot) = vacant { return Ok(slot); }
        let mut tail = directory;
        for _ in 0..MAX_DIRECTORY_ENTRIES / 16 {
            let next = self.next(tail)?;
            if next >= END {
                let cluster = self.stage(&[0])?;
                self.set_next(tail, next, cluster)?;
                self.flush()?;
                return Ok(Slot { lba: self.lba(cluster)?, offset: 0, data: [0; 32] });
            }
            tail = next;
        }
        Err(Error::DirectoryTooLarge)
    }

    fn fresh_slot(slot: Slot, name: &[u8; 11]) -> Slot {
        let mut result = Slot { data: [0; 32], ..slot };
        result.data[..11].copy_from_slice(name);
        result.data[11] = 0x20;
        for date in [16, 18, 24] { result.data[date] = 0x21; }
        result
    }

    // Validate the original chain before edits, then stage a new chain before
    // publishing the directory entry. Failed publication may leak clusters;
    // a possibly published chain must never be freed.
    fn validate_file(&self, slot: &Slot) -> Result<usize> {
        if slot.data[11] & 16 != 0 { return Err(Error::NotFile); }
        let size = dword(&slot.data, 28) as usize;
        let count = size.div_ceil(self.spc as usize * 512);
        if count as u32 > self.clusters { return Err(Error::Corrupt); }
        let mut cluster = Self::cluster(&slot.data);
        for _ in 0..count { cluster = self.next(cluster)?; }
        if (count == 0 && cluster != 0) || (count != 0 && cluster < END) { return Err(Error::Corrupt); }
        Ok(size)
    }

    fn release_chain(&self, mut cluster: u32) -> Result<()> {
        while cluster != 0 && cluster < END {
            let next = self.next(cluster)?;
            self.set_next(cluster, next, 0)?;
            cluster = next;
        }
        self.flush()
    }

    fn stage(&self, input: &[u8]) -> Result<u32> {
        if input.is_empty() { return Ok(0); }
        self.invalidate_free_count()?;
        let mut first = 0;
        let mut last = 0;
        let mut copied = 0;
        let result = (|| {
            let mut cluster = 2;
            let cluster_bytes = self.spc as usize * 512;
            while cluster <= self.clusters + 1 {
                let end = ((cluster / 128 + 1) * 128).min(self.clusters + 2);
                let fat = sector(self.device, self.fat + cluster / 128)?;
                let free = |id| dword(&fat, (id as usize % 128) * 4) & 0x0fff_ffff == 0;
                while cluster < end {
                    if !free(cluster) { cluster += 1; continue; }
                    let needed = (input.len() - copied).div_ceil(cluster_bytes) as u32;
                    let count = (cluster..end).take(needed as usize).take_while(|&id| free(id)).count() as u32;
                    self.edit_fat_run(cluster, count, 0, END)?;
                    if last == 0 {
                        first = cluster;
                    } else if let Err(error) = self.set_next(last, END, cluster) {
                        // A failed mirror rollback can leave the link ambiguous.
                        // Let cleanup follow the staged chain it can still read.
                        return Err(error);
                    }
                    last = cluster + count - 1;
                    let start_lba = self.lba(cluster)?;
                    for lba in start_lba..start_lba + count * self.spc {
                        let mut bytes = [0; 512];
                        let n = (input.len() - copied).min(512);
                        bytes[..n].copy_from_slice(&input[copied..copied + n]);
                        self.put(lba, &bytes)?;
                        copied += n;
                    }
                    if copied == input.len() { return self.flush(); }
                    cluster += count;
                }
            }
            Err(Error::Full)
        })();
        if let Err(error) = result {
            let _ = self.release_chain(first);
            return Err(error);
        }
        Ok(first)
    }

    fn save(&self, path: &str, data: &[u8], limit: usize, existing: bool) -> Result<()> {
        if data.len() > limit { return Err(Error::TooLarge); }
        let (directory, name) = self.parent_for_write(path)?;
        let (found, free) = self.slots(directory, &name)?;
        let (mut slot, old) = match found {
            Some(slot) => {
                self.validate_file(&slot)?;
                (slot, Self::cluster(&slot.data))
            }
            None if existing => return Err(Error::NotFound),
            None => (Self::fresh_slot(self.vacant_slot(directory, free)?, &name), 0),
        };
        let cluster = self.stage(data)?;
        slot.data[20..22].copy_from_slice(&((cluster >> 16) as u16).to_le_bytes());
        slot.data[26..28].copy_from_slice(&(cluster as u16).to_le_bytes());
        slot.data[28..32].copy_from_slice(&(data.len() as u32).to_le_bytes());
        self.store(&slot)?;
        self.flush()?;
        if old != 0 {
            self.invalidate_free_count()?;
            self.release_chain(old)?;
        }
        Ok(())
    }

    pub fn mkdir(&self, path: &str) -> Result<()> {
        let (directory, name) = self.parent_for_write(path)?;
        let (found, free) = self.slots(directory, &name)?;
        if found.is_some() { return Err(Error::Exists); }
        let mut slot = Self::fresh_slot(self.vacant_slot(directory, free)?, &name);
        let cluster = self.stage(&[0; 64])?;
        let mut bytes = [0; 512];
        for (offset, name, id) in [
            (0, b".          ", cluster),
            (32, b"..         ", if directory == self.root { 0 } else { directory }),
        ] {
            bytes[offset..offset+11].copy_from_slice(name);
            bytes[offset+11] = 16;
            bytes[offset+20..offset+22].copy_from_slice(&((id >> 16) as u16).to_le_bytes());
            bytes[offset+26..offset+28].copy_from_slice(&(id as u16).to_le_bytes());
        }
        if let Err(error) = self.put(self.lba(cluster)?, &bytes).and_then(|_| self.flush()) {
            let _ = self.release_chain(cluster);
            return Err(error);
        }
        slot.data[11] = 16;
        slot.data[20..22].copy_from_slice(&((cluster >> 16) as u16).to_le_bytes());
        slot.data[26..28].copy_from_slice(&(cluster as u16).to_le_bytes());
        self.store(&slot)?;
        self.flush()
    }

    pub fn rmdir(&self, path: &str) -> Result<()> {
        let (parent, name) = self.parent_for_write(path)?;
        let mut slot = self.slots(parent, &name)?.0.ok_or(Error::NotFound)?;
        if slot.data[11] & 16 == 0 { return Err(Error::NotDirectory); }
        let start = Self::cluster(&slot.data);
        if start == self.root || start == parent || dword(&slot.data, 28) != 0 {
            return Err(Error::Corrupt);
        }
        let first = self.lba(start)?;
        let head = sector(self.device, first)?;
        let up = Self::cluster(&head[32..64]);
        if &head[..11] != b".          " || head[11] & 0x18 != 16 || Self::cluster(&head[..32]) != start
            || &head[32..43] != b"..         " || head[43] & 0x18 != 16
            || (up != parent && !(parent == self.root && up == 0))
        {
            return Err(Error::Corrupt);
        }
        let mut occupied = false;
        self.entries(start, |lba, offset, entry| {
            occupied = (lba != first || offset >= 64)
                && entry[0] != 0 && entry[0] != 0xe5;
            occupied
        })?;
        if occupied { return Err(Error::DirectoryNotEmpty); }
        // The end-of-directory marker can appear before the end of the chain.
        // Validate that tail before unlinking or releasing any clusters.
        let mut cluster = start;
        for _ in 0..MAX_DIRECTORY_ENTRIES / 16 {
            cluster = self.next(cluster)?;
            if cluster >= END {
                self.invalidate_free_count()?;
                slot.data[0] = 0xe5;
                self.store(&slot)?;
                self.flush()?;
                return self.release_chain(start);
            }
        }
        Err(Error::Corrupt)
    }

    pub fn create(&self, path: &str) -> Result<()> {
        let (directory, name) = self.parent_for_write(path)?;
        let (found, vacant) = self.slots(directory, &name)?;
        if found.is_some() { return Err(Error::Exists); }
        self.store(&Self::fresh_slot(self.vacant_slot(directory, vacant)?, &name))?;
        self.flush()
    }
    pub fn write(&self, path: &str, data: &[u8]) -> Result<()> {
        self.save(path, data, crate::fat16::MAX_FILE_SIZE, true)
    }
    pub fn save_large(&self, path: &str, data: &[u8]) -> Result<()> {
        self.save(path, data, crate::fat16::MAX_PROGRAM_SIZE, false)
    }
    pub fn save_image(&self, path: &str, data: &[u8]) -> Result<()> {
        self.save(path, data, crate::stream_protocol::MAX_FILE, false)
    }
    pub fn delete(&self, path: &str) -> Result<()> {
        let (directory, name) = self.parent_for_write(path)?;
        let mut slot = self.slots(directory, &name)?.0.ok_or(Error::NotFound)?;
        self.validate_file(&slot)?;
        self.invalidate_free_count()?;
        slot.data[0] = 0xe5;
        self.store(&slot)?;
        self.flush()?;
        self.release_chain(Self::cluster(&slot.data))
    }
    pub fn rename(&self, source: &str, dest: &str) -> Result<()> {
        let (from, name) = self.parent_for_write(source)?;
        let mut slot = self.slots(from, &name)?.0.ok_or(Error::NotFound)?;
        self.validate_file(&slot)?;
        let (to, name) = self.parent_for_write(dest)?;
        let (found, _) = self.slots(to, &name)?;
        if found.is_some() { return Err(Error::Exists); }
        if from != to {
            // Copy file data first. A failed source removal leaves an independent
            // copy, never two entries owning the same cluster chain.
            let size = dword(&slot.data, 28) as usize;
            if size > crate::fat16::MAX_PROGRAM_SIZE { return Err(Error::TooLarge); }
            #[cfg(not(test))]
            {
                let frames = crate::loader::Frames::new(size.max(1).div_ceil(4096)).ok_or(Error::OutOfMemory)?;
                let data = unsafe { core::slice::from_raw_parts_mut(frames.base() as *mut u8, size) };
                return self.transfer_tree(source, dest, true, data);
            }
            #[cfg(test)]
            return Err(Error::ReadOnly);
        }
        slot.data[..11].copy_from_slice(&name);
        self.store(&slot)?;
        self.flush()
    }
    pub fn transfer_tree(&self, source: &str, dest: &str, moving: bool, buffer: &mut [u8]) -> Result<()> {
        let (directory, name) = self.parent_for_write(dest)?;
        if self.slots(directory, &name)?.0.is_some() { return Err(Error::Exists); }
        if moving {
            let (directory, name) = self.parent_for_write(source)?;
            self.slots(directory, &name)?.0.ok_or(Error::NotFound)?;
        }
        let size = self.read(source, 0, buffer, crate::fat16::MAX_PROGRAM_SIZE, true)?;
        self.save_large(dest, &buffer[..size])?;
        if moving { self.delete(source)?; }
        Ok(())
    }
}
