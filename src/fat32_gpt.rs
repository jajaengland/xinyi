use super::{dword, sector, Error, Fat32, Result};
use crate::blockdev::BlockDevice;

const BASIC_DATA: [u8; 16] = [
    0xa2, 0xa0, 0xd0, 0xeb, 0xe5, 0xb9, 0x33, 0x44,
    0x87, 0xc0, 0x68, 0xb6, 0xb7, 0x26, 0x99, 0xc7,
];
const EFI_SYSTEM: [u8; 16] = [
    0x28, 0x73, 0x2a, 0xc1, 0x1f, 0xf8, 0xd2, 0x11,
    0xba, 0x4b, 0x00, 0xa0, 0xc9, 0x3e, 0xc9, 0x3b,
];
const MAX_ENTRIES: usize = 128;

fn lba(bytes: &[u8], offset: usize) -> Result<u32> {
    if dword(bytes, offset + 4) != 0 { return Err(Error::InvalidVolume); }
    Ok(dword(bytes, offset))
}

fn crc32(mut crc: u32, bytes: &[u8]) -> u32 {
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    crc
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Partition {
    pub number: u8,
    pub start: u32,
    pub end: u32,
    pub kind: Kind,
    pub(crate) id: [u8; 16],
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind { Data, Efi, Other }

pub(crate) type Table = [Option<Partition>; MAX_ENTRIES];

pub(crate) fn table(device: &dyn BlockDevice) -> Result<Table> {
    let mut header = sector(device, 1)?;
    let header_bytes = dword(&header, 12) as usize;
    if &header[..8] != b"EFI PART" || dword(&header, 8) != 0x10000
        || !(92..=512).contains(&header_bytes) || dword(&header, 20) != 0
    {
        return Err(Error::InvalidVolume);
    }
    let expected = dword(&header, 16);
    header[16..20].fill(0);
    if !crc32(u32::MAX, &header[..header_bytes]) != expected { return Err(Error::Corrupt); }

    let (first, last, backup, array) = (lba(&header, 40)?, lba(&header, 48)?,
                                      lba(&header, 32)?, lba(&header, 72)?);
    let count = dword(&header, 80) as usize;
    if lba(&header, 24)? != 1 || backup.checked_add(1) != Some(device.block_count())
        || array < 2 || first < 34 || first > last || last >= backup
        || !(1..=MAX_ENTRIES).contains(&count) || dword(&header, 84) != 128
        || array.checked_add(count.div_ceil(4) as u32).is_none_or(|end| end > first)
    {
        return Err(Error::InvalidVolume);
    }

    let mut partitions = [None; MAX_ENTRIES];
    let mut crc = u32::MAX;
    for (block, group) in partitions[..count].chunks_mut(4).enumerate() {
        let bytes = sector(device, array + block as u32)?;
        crc = crc32(crc, &bytes[..group.len() * 128]);
        for (index, (slot, entry)) in group.iter_mut().zip(bytes.chunks_exact(128)).enumerate() {
            if entry[..16] == [0; 16] { continue; }
            let (start, end) = (lba(entry, 32)?, lba(entry, 40)?);
            if start < first || start > end || end > last { return Err(Error::Corrupt); }
            let kind = if entry[..16] == BASIC_DATA { Kind::Data }
                       else if entry[..16] == EFI_SYSTEM { Kind::Efi }
                       else { Kind::Other };
            *slot = Some(Partition { number: (block * 4 + index + 1) as u8, start, end, kind, id: entry[16..32].try_into().unwrap() });
        }
    }
    if !crc != dword(&header, 88) { return Err(Error::Corrupt); }
    for (index, candidate) in partitions[..count].iter().enumerate() {
        let Some(candidate) = candidate else { continue; };
        if partitions[..index].iter().flatten()
            .any(|other| candidate.start <= other.end && other.start <= candidate.end)
        {
            return Err(Error::Corrupt);
        }
    }

    Ok(partitions)
}

pub(super) fn open(device: &dyn BlockDevice) -> Result<Fat32<'_>> {
    for partition in table(device)?.into_iter().flatten().filter(|p| p.kind == Kind::Data) {
        let boot = sector(device, partition.start)?;
        match Fat32::at(device, partition.start, partition.end - partition.start + 1, &boot) {
            Ok(mut fs) => {
                fs.gpt = true;
                return Ok(fs);
            }
            Err(Error::InvalidVolume) => (),
            Err(error) => return Err(error),
        }
    }
    Err(Error::InvalidVolume)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct InstallPreview {
    pub data: Partition,
    pub efi: Option<Partition>,
    pub multiple_efi: bool,
    pub other_count: usize,
}

// A preview identifies an existing FAT32 data volume. Boot files and the
// data volume require separate validation before any future write path.
pub(crate) fn preview_install(device: &dyn BlockDevice, target: Partition) -> Result<InstallPreview> {
    if !crate::fat16::protective_mbr(&sector(device, 0)?) {
        return Err(Error::DiskChanged);
    }
    let layout = table(device)?;
    let data = layout[usize::from(target.number) - 1].filter(|entry| *entry == target)
        .ok_or(Error::DiskChanged)?;
    if data.kind != Kind::Data { return Err(Error::InvalidVolume); }
    Fat32::at(device, data.start, data.end - data.start + 1, &sector(device, data.start)?)?;
    let mut efis = layout.iter().flatten().filter(|entry| entry.kind == Kind::Efi);
    let efi = efis.next().copied();
    let multiple_efi = efis.next().is_some();
    Ok(InstallPreview {
        data,
        efi: if multiple_efi { None } else { efi },
        multiple_efi,
        other_count: layout.iter().flatten().count() - 1 - usize::from(efi.is_some() && !multiple_efi),
    })
}


// Resolve an installed volume by its partition UUID, regardless of its slot.
pub(crate) fn installed(device: &dyn BlockDevice, id: [u8; 16]) -> Result<Option<Fat32<'_>>> {
    if !crate::fat16::protective_mbr(&sector(device, 0)?) { return Ok(None); }
    let layout = table(device)?;
    let mut matches = layout.iter().flatten().filter(|entry| entry.id == id);
    let Some(partition) = matches.next() else { return Ok(None); };
    if matches.next().is_some() || partition.kind != Kind::Data { return Err(Error::Corrupt); }
    Fat32::at(device, partition.start, partition.end - partition.start + 1,
              &sector(device, partition.start)?).map(Some).map_err(|error| {
        if error == Error::InvalidVolume { Error::Corrupt } else { error }
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct FreshLayout {
    pub sectors: u32,
    pub efi_start: u32,
    pub data_start: u32,
    pub data_end: u32,
    mbr: [u8; 512],
}

impl FreshLayout {
    pub(crate) fn inspect(device: &dyn BlockDevice) -> Result<Self> {
        crate::fat16::require_full_disk(device)?;
        let sectors = device.block_count();
        let efi_start = 2048;
        let data_start = efi_start + 131_072; // 64 MiB EFI System Partition
        let data_end = sectors.checked_sub(34).ok_or(Error::DiskTooSmall)?;
        let data_sectors = data_end.checked_sub(data_start).ok_or(Error::DiskTooSmall)? + 1;
        Fat32Geometry::new(data_sectors)?;
        Ok(Self { sectors, efi_start, data_start, data_end, mbr: sector(device, 0)? })
    }

    #[inline(never)]
    pub(crate) fn create(self, device: &dyn BlockDevice, ids: [[u8; 16]; 3]) -> Result<InstallPreview> {
        if Self::inspect(device)? != self { return Err(Error::DiskChanged); }
        let efi = Partition { number: 1, start: self.efi_start, end: self.data_start - 1, kind: Kind::Efi, id: ids[1] };
        let data = Partition { number: 2, start: self.data_start, end: self.data_end, kind: Kind::Data, id: ids[2] };
        format_fat32(device, efi)?;
        format_fat32(device, data)?;

        let mut entries = [0; 512];
        for (i, (partition, kind, name)) in [(efi, EFI_SYSTEM, "Xinyi EFI"), (data, BASIC_DATA, "Xinyi Data")].into_iter().enumerate() {
            let entry = &mut entries[i*128..(i+1)*128];
            entry[..16].copy_from_slice(&kind);
            entry[16..32].copy_from_slice(&partition.id);
            put64(entry, 32, partition.start);
            put64(entry, 40, partition.end);
            for (index, byte) in name.bytes().enumerate() { entry[56+index*2] = byte; }
        }
        let zero = [0; 512];
        let mut crc = crc32(u32::MAX, &entries);
        for _ in 1..32 { crc = crc32(crc, &zero); }
        let last = self.sectors - 1;
        for (current, alternate, array) in [(last, 1, last - 32), (1, last, 2)] {
            write(device, array, &entries)?;
            for offset in 1..32 { write(device, array + offset, &zero)?; }
            let mut header = [0; 512];
            header[..8].copy_from_slice(b"EFI PART");
            put32(&mut header, 8, 0x10000);
            put32(&mut header, 12, 92);
            put64(&mut header, 24, current);
            put64(&mut header, 32, alternate);
            put64(&mut header, 40, 34);
            put64(&mut header, 48, self.data_end);
            header[56..72].copy_from_slice(&ids[0]);
            put64(&mut header, 72, array);
            put32(&mut header, 80, 128);
            put32(&mut header, 84, 128);
            put32(&mut header, 88, !crc);
            let checksum = !crc32(u32::MAX, &header[..92]);
            put32(&mut header, 16, checksum);
            write(device, current, &header)?;
        }
        let mut mbr = [0; 512];
        mbr[447..453].copy_from_slice(&[0, 2, 0, 0xee, 0xff, 0xff]);
        mbr[453] = 0xff;
        put32(&mut mbr, 454, 1);
        put32(&mut mbr, 458, last);
        mbr[510..].copy_from_slice(&[0x55, 0xaa]);
        write(device, 0, &mbr)?;
        if !device.flush() { return Err(Error::Io); }
        preview_install(device, data)
    }
}

struct Fat32Geometry {
    spc: u32,
    fat: u32,
}
impl Fat32Geometry {
    fn new(total: u32) -> Result<Self> {
        // Prefer larger clusters on large disks to keep the allocation tables small.
        let preferred = match total {
            0..=1_048_575 => 1,
            1_048_576..=16_777_215 => 8,
            16_777_216..=67_108_863 => 16,
            67_108_864..=134_217_727 => 32,
            _ => 64,
        };
        let available = total.checked_sub(32).ok_or(Error::DiskTooSmall)?;
        let fat = (u64::from(available) + u64::from(2 * preferred))
            .div_ceil(u64::from(preferred * 128 + 2)) as u32;
        let clusters = available.checked_sub(fat * 2).ok_or(Error::DiskTooSmall)? / preferred;
        if !(65_525..=0x0fff_ffee).contains(&clusters) { return Err(Error::DiskTooSmall); }
        Ok(Self { spc: preferred, fat })
    }
}

fn put32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at+4].copy_from_slice(&value.to_le_bytes());
}
fn put64(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at+8].copy_from_slice(&u64::from(value).to_le_bytes());
}
fn write(device: &dyn BlockDevice, lba: u32, bytes: &[u8; 512]) -> Result<()> {
    if device.write_block(lba, bytes) { Ok(()) } else { Err(Error::Io) }
}

fn format_fat32(device: &dyn BlockDevice, partition: Partition) -> Result<()> {
    let total = partition.end - partition.start + 1;
    let geometry = Fat32Geometry::new(total)?;
    let mut boot = [0; 512];
    boot[..11].copy_from_slice(b"\xeb\x58\x90XINYI   ");
    boot[11..13].copy_from_slice(&512u16.to_le_bytes());
    boot[13..17].copy_from_slice(&[geometry.spc as u8, 32, 0, 2]);
    boot[21] = 0xf8;
    boot[24..28].copy_from_slice(&[63, 0, 255, 0]);
    put32(&mut boot, 28, partition.start);
    put32(&mut boot, 32, total);
    put32(&mut boot, 36, geometry.fat);
    put32(&mut boot, 44, 2);
    boot[48..52].copy_from_slice(&[1, 0, 6, 0]);
    boot[64] = 0x80;
    boot[66] = 0x29;
    boot[67..71].copy_from_slice(&partition.id[..4]);
    boot[71..90].copy_from_slice(b"XINYI      FAT32   ");
    boot[510..512].copy_from_slice(&[0x55, 0xaa]);
    let mut info = [0; 512];
    put32(&mut info, 0, 0x4161_5252);
    put32(&mut info, 484, 0x6141_7272);
    put32(&mut info, 488, u32::MAX);
    put32(&mut info, 492, u32::MAX);
    put32(&mut info, 508, 0xaa55_0000);

    let zero = [0; 512];
    for offset in 0..32 + geometry.fat * 2 + geometry.spc {
        write(device, partition.start + offset, &zero)?;
    }
    let mut fat = [0; 512];
    put32(&mut fat, 0, 0x0fff_fff8);
    put32(&mut fat, 4, 0x0fff_ffff);
    put32(&mut fat, 8, 0x0fff_ffff);
    for offset in [32, 32 + geometry.fat] { write(device, partition.start + offset, &fat)?; }
    for offset in [1, 7] { write(device, partition.start + offset, &info)?; }
    for offset in [6, 0] { write(device, partition.start + offset, &boot)?; }
    if !device.flush() { return Err(Error::Io); }
    Ok(())
}

pub(crate) fn mbr_fat32_sectors(device: &dyn BlockDevice) -> Result<u32> {
    crate::fat16::require_full_disk(device)?;
    let sectors = device.block_count().checked_sub(2048 + 33).ok_or(Error::DiskTooSmall)?;
    Fat32Geometry::new(sectors)?;
    Ok(sectors)
}

pub(crate) fn format_mbr_fat32(device: &dyn BlockDevice) -> Result<()> {
    let size = mbr_fat32_sectors(device)?;
    let zero = [0; 512];
    write(device, 0, &zero)?;
    if !device.flush() { return Err(Error::Io); }
    for lba in (1..34).chain(device.block_count()-33..device.block_count()) {
        write(device, lba, &zero)?;
    }
    let partition = Partition { number: 1, start: 2048, end: 2048 + size - 1,
                                kind: Kind::Data, id: [0; 16] };
    format_fat32(device, partition)?;
    let mut mbr = [0; 512];
    mbr[446..454].copy_from_slice(&[0x80, 0xfe, 0xff, 0xff, 0x0c, 0xfe, 0xff, 0xff]);
    put32(&mut mbr, 454, partition.start);
    put32(&mut mbr, 458, size);
    mbr[510..].copy_from_slice(&[0x55, 0xaa]);
    write(device, 0, &mbr)?;
    if !device.flush() { return Err(Error::Io); }
    Ok(())
}
