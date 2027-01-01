use std::{cell::{Cell, RefCell}, collections::BTreeMap};

#[path = "../src/blockdev.rs"]
mod blockdev;
#[path = "../src/fat16.rs"]
mod fat16;
#[path = "../src/fat32.rs"]
mod fat32;
#[path = "../src/fs_path.rs"]
mod fs_path;
#[path = "../src/stream_protocol.rs"]
mod stream_protocol;

use blockdev::BlockDevice;
use fat16::Error;
use fat32::Fat32;

const FAT: u32 = 32;
const STRIDE: u32 = 544;
const ROOT: u32 = FAT + STRIDE * 2;

#[derive(Default)]
struct Disk {
    sectors: RefCell<BTreeMap<u32, [u8; 512]>>,
    fail: Cell<Option<u32>>,
    fat_reads: Cell<usize>,
    batches: Cell<usize>,
}
impl BlockDevice for Disk {
    fn read_block(&self, block: u32, buffer: &mut [u8]) -> bool {
        if block >= self.block_count() { return false; }
        if (FAT..ROOT).contains(&block) { self.fat_reads.set(self.fat_reads.get()+1); }
        buffer.copy_from_slice(self.sectors.borrow().get(&block).unwrap_or(&[0; 512]));
        true
    }
    fn read_blocks(&self, block: u32, buffer: &mut [u8]) -> bool {
        if buffer.len() > 512 { self.batches.set(self.batches.get()+1); }
        buffer.chunks_exact_mut(512).enumerate().all(|(offset,data)|self.read_block(block+offset as u32,data))
    }
    fn write_block(&self, block: u32, buffer: &[u8]) -> bool {
        self.sectors.borrow_mut().insert(block, buffer.try_into().unwrap());
        if self.fail.get() == Some(block) {
            self.fail.set(None);
            return false;
        }
        true
    }
    fn block_count(&self) -> u32 { 69632 }
    fn block_size(&self) -> usize { 512 }
}

fn formatted_disk() -> Disk {
    let disk = Disk::default();
    let mut boot = [0; 512];
    boot[11..17].copy_from_slice(&[0, 2, 1, FAT as u8, 0, 2]);
    boot[21] = 0xf8;
    boot[32..36].copy_from_slice(&disk.block_count().to_le_bytes());
    boot[36..40].copy_from_slice(&STRIDE.to_le_bytes());
    boot[44] = 2;
    boot[510..].copy_from_slice(&[0x55, 0xaa]);
    disk.write_block(0, &boot);
    let mut fat = [0; 512];
    for (index, value) in [0x0fff_fff8u32, 0x0fff_ffff, 0x0fff_ffff].into_iter().enumerate() {
        fat[index*4..index*4+4].copy_from_slice(&value.to_le_bytes());
    }
    for lba in [FAT, FAT + STRIDE] { disk.write_block(lba, &fat); }
    disk
}

#[test]
fn failed_mirror_write_preserves_existing_file_and_restores_fat() {
    let disk=formatted_disk();
    let fs = Fat32::new(&disk).unwrap();
    fs.save_large("NOTE.TXT", b"original").unwrap();
    let old_fat = disk.sectors.borrow()[&FAT];
    let old_root = disk.sectors.borrow()[&ROOT];
    disk.fail.set(Some(FAT + STRIDE));
    assert_eq!(fs.save_large("NOTE.TXT", &[7; 1536]), Err(Error::Io));
    assert_eq!(disk.sectors.borrow()[&FAT], old_fat);
    assert_eq!(disk.sectors.borrow()[&(FAT + STRIDE)], old_fat);
    assert_eq!(disk.sectors.borrow()[&ROOT], old_root);
    let mut output = [0; 8];
    assert_eq!(Fat32::new(&disk).unwrap().read_at("NOTE.TXT", 0, &mut output), Ok(8));
    assert_eq!(&output, b"original");
}

#[test]
fn unaligned_reads_cache_fat_sectors_and_batch_contiguous_data() {
    let disk = formatted_disk();
    let fs = Fat32::new(&disk).unwrap();
    let payload: Vec<u8> = (0..131_075).map(|i| ((i / 277 + i) % 251) as u8).collect();
    fs.save_image("WALL.BMP", &payload).unwrap();
    disk.fat_reads.set(0);
    disk.batches.set(0);
    let mut result = vec![0;payload.len()];
    let length = fs.read_at("WALL.BMP", 23, &mut result).unwrap();
    assert_eq!(&result[..length], &payload[23..]);
    assert!(disk.fat_reads.get() <= 4);
    assert!(disk.batches.get() > 0);
}
