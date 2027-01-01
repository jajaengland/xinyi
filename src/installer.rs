// Shared console and graphical installation engine.
#[path = "installer_update.rs"]
mod update;
use crate::{
    blockdev::BlockDevice,
    bootdisk::{self, FileSystem, InstallPlan, Kernel},
    diskfs,
    fat16::{Error, Result},
};
const MBR: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/disk_mbr.bin"));
const STAGE2: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/disk_stage2.bin"));
static mut PENDING: Option<InstallPlan> = None;
struct AppCopy {path:crate::fs_path::Path,frames:Option<crate::loader::Frames>,size:usize}
static mut COPIES:[Option<AppCopy>;64]=[const {None};64];
extern "C" {
    static _kernel_start: u8;
    static _kernel_file_end: u8;
    static _kernel_end: u8;
    static _kernel_snapshot_start: u8;
    fn _start();
}
fn image() -> Result<(&'static [u8], Kernel)> {
    let start = core::ptr::addr_of!(_kernel_start) as u32;
    let bytes = core::ptr::addr_of!(_kernel_file_end) as u32 - start;
    let memory = core::ptr::addr_of!(_kernel_end) as u32 - start;
    if start != bootdisk::LOAD || bytes == 0 || bytes as usize > bootdisk::MAX_IMAGE {
        return Err(Error::InvalidKernel);
    }
    let data = unsafe {
        core::slice::from_raw_parts(core::ptr::addr_of!(_kernel_snapshot_start), bytes as usize)
    };
    let kernel = Kernel {
        entry: _start as *const () as u32,
        bytes,
        memory,
        checksum: bootdisk::checksum(data),
    };
    kernel.validate()?;
    Ok((data, kernel))
}
pub fn cancel() {
    unsafe {
        *core::ptr::addr_of_mut!(PENDING) = None;
        *core::ptr::addr_of_mut!(COPIES) = [const {None};64];
    }
}
#[inline(never)]
fn collect_apps(copies: &mut [Option<AppCopy>; 64]) -> Result<()> {
    if diskfs::is_mounted() {
        let root=crate::fs_path::Path::parse("/APPS",&crate::fs_path::Path::ROOT)?;
        let tree=match crate::app_tree::Tree::scan(root) {Ok(tree)=>Some(tree),Err(Error::NotFound)=>None,Err(e)=>return Err(e)};
        if let Some(tree)=tree {
            for (index,item) in tree.items[..tree.len].iter().enumerate() {
                let frames=if item.directory {None}else {
                    let frames=crate::loader::Frames::new(item.size.max(1).div_ceil(4096)).ok_or(Error::OutOfMemory)?;
                    let mut path=[0;105];let n=item.path.encode(&mut path);
                    let data=unsafe{core::slice::from_raw_parts_mut(frames.base() as *mut u8,(frames.top()-frames.base()) as usize)};
                    if diskfs::read_image(core::str::from_utf8(&path[..n]).unwrap(),data)?!=item.size {return Err(Error::Corrupt);}
                    Some(frames)
                };
                copies[index]=Some(AppCopy{path:item.path,frames,size:item.size});
            }
        }
    }
    Ok(())
}
pub fn prepare_friendly(destination:Option<usize>)->Result<InstallPlan> {
    if diskfs::live_boot() { return Err(Error::ReadOnly); }
    prepare_legacy(destination, FileSystem::Fat16)
}

pub(crate) fn prepare_legacy(destination: Option<usize>, filesystem: FileSystem) -> Result<InstallPlan> {
    cancel();
    if destination.is_none()&&diskfs::boot_selected() {return Err(Error::FirmwareDestination);}
    let mut copies = [const { None }; 64];
    collect_apps(&mut copies)?;
    if destination.is_none() && diskfs::is_mounted() { diskfs::unmount()?; }
    if let Some(number)=destination {diskfs::select_install_drive(number)?;}
    let plan=prepare(filesystem)?;
    let count=copies.iter().flatten().count();
    crate::println!("Application files to copy from /APPS: {} (matching destination files are replaced).",count);
    if count==0 {crate::println!("No application source is mounted; this is a kernel-only installation.");}
    unsafe {*core::ptr::addr_of_mut!(COPIES)=copies;}
    Ok(plan)
}
fn prepare(filesystem: FileSystem) -> Result<InstallPlan> {
    cancel();
    if diskfs::is_mounted() {
        return Err(Error::Mounted);
    }
    let (_, kernel) = image()?;
    diskfs::init_install_disk()?;
    diskfs::refuse_install_target()?;
    let mut plan = bootdisk::plan_for(diskfs::device(), kernel, filesystem)?;
    plan.target = diskfs::target()?;
    unsafe {
        *core::ptr::addr_of_mut!(PENDING) = Some(plan);
    }
    Ok(plan)
}
pub fn confirm() -> Result<()> {
    confirm_with_progress(|_, _| {})
}
pub fn confirm_with_progress(mut progress: impl FnMut(usize, usize)) -> Result<()> {
    let plan = unsafe { *core::ptr::addr_of!(PENDING) };
    let copies=unsafe {core::mem::replace(&mut *core::ptr::addr_of_mut!(COPIES),[const {None};64])};
    cancel();
    let plan = plan.ok_or(Error::InstallConfirmationRequired)?;
    if diskfs::is_mounted() {
        return Err(Error::Mounted);
    }
    diskfs::init_install_disk()?;
    diskfs::refuse_install_target()?;
    if diskfs::device().block_count() != plan.disk_sectors || diskfs::target()? != plan.target {
        return Err(Error::Io);
    }
    let (bytes, kernel) = image()?;
    if kernel != plan.kernel {
        return Err(Error::InvalidKernel);
    }
    let total = copies.iter().flatten().count() + 1;
    progress(0, total);
    bootdisk::install(diskfs::device(), plan, bytes, MBR, STAGE2)?;
    progress(1, total);
    if plan.filesystem == FileSystem::Fat32 {
        let fs = crate::fat32::Fat32::new(diskfs::device())?;
        write_fat32_apps(&fs, &copies, |index| progress(index+1, total))?;
    } else if copies.iter().any(Option::is_some) {
        let result=(|| {
            let fs=crate::fat16::Fat16::new(diskfs::device())?;
            match fs.mkdir("/APPS") {Ok(())|Err(Error::Exists)=>(),Err(e)=>return Err(e)}
            for (index, app) in copies.iter().flatten().enumerate() {
                let mut path=[0u8;105];let n=app.path.encode(&mut path);
                let path=core::str::from_utf8(&path[..n]).map_err(|_|Error::InvalidName)?;
                if let Some(frames)=&app.frames {
                    match fs.create(path) {Ok(())|Err(Error::Exists)=>(),Err(e)=>return Err(e)}
                    let data=unsafe{core::slice::from_raw_parts(frames.base() as *const u8,app.size)};
                    fs.save_image(path,data)?;
                }else {match fs.mkdir(path) {Ok(())|Err(Error::Exists)=>(),Err(e)=>return Err(e)}}
                progress(index + 2, total);
            }Ok(())
        })();
        if let Err(error)=result {crate::println!("Kernel installed, but copying applications failed: {}",error.message());return Err(error);}
    }
    Ok(())
}

use crate::fat32::gpt::{FreshLayout, InstallPreview, Partition};

const EFI_SOURCE: &str = "/UEFI.EFI";
const EFI_DEST: &str = "/EFI/BOOT/BOOTX64.EFI";
const EFI_PREVIOUS: &str = "/EFI/BOOT/XINYIOLD.EFI";
const TARGET_MARKER: &[u8; 16] = b"XINYI-GPT-TARGET";

struct PartitionDevice<'a> {
    device: &'a dyn BlockDevice,
    partition: Partition,
}
impl BlockDevice for PartitionDevice<'_> {
    fn read_block(&self, block: u32, buffer: &mut [u8]) -> bool {
        block < self.block_count() && self.device.read_block(self.partition.start + block, buffer)
    }
    fn write_block(&self, block: u32, buffer: &[u8]) -> bool {
        block < self.block_count() && self.device.write_block(self.partition.start + block, buffer)
    }
    fn block_count(&self) -> u32 { self.partition.end - self.partition.start + 1 }
    fn block_size(&self) -> usize { 512 }
    fn flush(&self) -> bool { self.device.flush() }
}

enum EfiVolume<'a> {
    Fat16(crate::fat16::Fat16<'a>),
    Fat32(crate::fat32::Fat32<'a>),
}
impl<'a> EfiVolume<'a> {
    fn open(device: &'a PartitionDevice<'_>) -> Result<Self> {
        match crate::fat16::Fat16::new(device) {
            Ok(fs) if fs.start_sector() == 0 => Ok(Self::Fat16(fs)),
            Err(Error::InvalidVolume) => {
                let boot = crate::fat32::sector(device, 0)?;
                crate::fat32::Fat32::at(device, 0, device.block_count(), &boot).map(Self::Fat32)
            }
            Ok(_) => Err(Error::InvalidVolume),
            Err(error) => Err(error),
        }
    }
    fn file_size(&self, path: &str) -> Result<usize> {
        match self {
            Self::Fat16(fs) => fs.file_size(path),
            Self::Fat32(fs) => fs.file_size(path),
        }
    }
    fn read_image(&self, path: &str, bytes: &mut [u8]) -> Result<usize> {
        match self {
            Self::Fat16(fs) => fs.read_image(path, bytes),
            Self::Fat32(fs) => fs.read(path, 0, bytes, crate::stream_protocol::MAX_FILE, true),
        }
    }
    fn save_image(&self, path: &str, bytes: &[u8]) -> Result<()> {
        match self {
            Self::Fat16(fs) => fs.save_image(path, bytes),
            Self::Fat32(fs) => fs.save_image(path, bytes),
        }
    }
    fn require_unused_path(&self) -> Result<()> {
        let result = self.file_size(EFI_DEST);
        match result { Err(Error::NotFound) => Ok(()), Ok(_) | Err(Error::NotFile) => Err(Error::Exists), Err(error) => Err(error) }
    }
    fn publish(&self, loader: &[u8]) -> Result<()> {
        self.require_unused_path()?;
        for path in ["/EFI", "/EFI/BOOT"] {
            let outcome = match self {
                Self::Fat16(fs) => fs.mkdir(path),
                Self::Fat32(fs) => fs.mkdir(path),
            };
            match outcome { Ok(()) | Err(Error::Exists) => (), Err(error) => return Err(error) }
        }
        self.save_image(EFI_DEST, loader)
    }
}

pub(crate) fn has_efi_loader() -> bool {
    diskfs::file_size(EFI_SOURCE).is_ok_and(|size| (32..=crate::stream_protocol::MAX_FILE).contains(&size))
}

fn require_new_install(data: &crate::fat32::Fat32<'_>, efi: &EfiVolume<'_>) -> Result<()> {
    match data.is_directory("/APPS") {
        Err(Error::NotFound) => (),
        Ok(()) | Err(Error::NotDirectory) => return Err(Error::Exists),
        Err(error) => return Err(error),
    }
    efi.require_unused_path()
}

fn with_partition_install<T>(number: usize, plan: InstallPreview,
    run: impl FnOnce(crate::fat32::Fat32<'_>, EfiVolume<'_>) -> Result<T>,
) -> Result<T> {
    diskfs::with_installer_drive(number, |device| {
        if crate::fat32::gpt::preview_install(device, plan.data)? != plan || plan.data.id == [0; 16] {
            return Err(Error::DiskChanged);
        }
        let esp = PartitionDevice { device, partition: plan.efi.ok_or(Error::InvalidVolume)? };
        let disk = PartitionDevice { device, partition: plan.data };
        let data = crate::fat32::Fat32::at(&disk, 0, disk.block_count(), &crate::fat32::sector(&disk, 0)?)?;
        let efi = EfiVolume::open(&esp)?;
        run(data, efi)
    })
}

pub(crate) fn check_partition(number: usize, plan: InstallPreview) -> Result<()> {
    with_partition_install(number, plan, |data, efi| require_new_install(&data, &efi))
}

pub(crate) fn install_partition(number: usize, plan: InstallPreview, mut progress: impl FnMut(usize, usize)) -> Result<()> {
    let mut payload = stage_efi()?;
    let loader = patch_loader(&mut payload.frames, payload.size, payload.offset, plan.data.id);
    with_partition_install(number, plan, |data, efi| {
        require_new_install(&data, &efi)?;
        copy_efi_install(data, efi, payload.apps.entries(), loader, &mut progress)
    })
}

pub(crate) fn preview_fresh_gpt(number: usize) -> Result<FreshLayout> {
    diskfs::with_installer_drive(number, FreshLayout::inspect)
}

#[inline(never)]
pub(crate) fn install_fresh_gpt(number: usize, layout: FreshLayout,
    mut progress: impl FnMut(usize, usize)) -> Result<()>
{
    let mut payload = stage_efi()?;
    let ids = [random_guid()?, random_guid()?, random_guid()?];
    if ids[0] == ids[1] || ids[0] == ids[2] || ids[1] == ids[2] { return Err(Error::Io); }
    let loader = patch_loader(&mut payload.frames, payload.size, payload.offset, ids[2]);
    diskfs::with_installer_drive(number, |device| {
        progress(0, payload.apps.entries().iter().flatten().count() + 1);
        let plan = layout.create(device, ids)?;
        let esp = PartitionDevice { device, partition: plan.efi.ok_or(Error::InvalidVolume)? };
        let disk = PartitionDevice { device, partition: plan.data };
        let data = crate::fat32::Fat32::at(&disk, 0, disk.block_count(), &crate::fat32::sector(&disk, 0)?)?;
        copy_efi_install(data, EfiVolume::open(&esp)?, payload.apps.entries(), loader, &mut progress)
    })
}

pub(crate) fn can_create_gpt_ids() -> bool {
    core::arch::x86::__cpuid(1).ecx & (1 << 30) != 0
}

fn random_guid() -> Result<[u8; 16]> {
    if !can_create_gpt_ids() { return Err(Error::Io); }
    let mut id = [0; 16];
    for chunk in id.chunks_exact_mut(4) {
        let mut success = false;
        for _ in 0..16 {
            let (value, carry): (u32, u8);
            unsafe {
                core::arch::asm!("rdrand {value:e}", "setc {carry}",
                    value = out(reg) value, carry = out(reg_byte) carry, options(nomem, nostack));
            }
            if carry != 0 {
                chunk.copy_from_slice(&value.to_le_bytes());
                success = true;
                break;
            }
        }
        if !success { return Err(Error::Io); }
    }
    id[7] = (id[7] & 0x0f) | 0x40;
    id[8] = (id[8] & 0x3f) | 0x80;
    Ok(id)
}

struct EfiPayload {
    frames: crate::loader::Frames,
    size: usize,
    offset: usize,
    apps: StagedApps,
}
fn patch_loader(frames: &mut crate::loader::Frames, size: usize, offset: usize, id: [u8; 16]) -> &[u8] {
    let bytes = unsafe { core::slice::from_raw_parts_mut(frames.base() as *mut u8, size) };
    bytes[offset + 16..offset + 32].copy_from_slice(&id);
    bytes
}

struct StagedApps(crate::loader::Frames);
impl StagedApps {
    fn new() -> Result<Self> {
        let size = core::mem::size_of::<[Option<AppCopy>; 64]>();
        let frames = crate::loader::Frames::new(size.div_ceil(4096)).ok_or(Error::OutOfMemory)?;
        let entries = frames.base() as *mut Option<AppCopy>;
        for index in 0..64 { unsafe { entries.add(index).write(None); } }
        Ok(Self(frames))
    }
    fn entries(&self) -> &[Option<AppCopy>; 64] {
        unsafe { &*(self.0.base() as *const [Option<AppCopy>; 64]) }
    }
    fn entries_mut(&mut self) -> &mut [Option<AppCopy>; 64] {
        unsafe { &mut *(self.0.base() as *mut [Option<AppCopy>; 64]) }
    }
}
impl Drop for StagedApps {
    fn drop(&mut self) {
        unsafe { core::ptr::drop_in_place(self.0.base() as *mut [Option<AppCopy>; 64]); }
    }
}

#[inline(never)]
fn stage_loader() -> Result<(crate::loader::Frames, usize, usize)> {
    let size = diskfs::file_size(EFI_SOURCE)?;
    if !has_efi_loader() { return Err(Error::InvalidKernel); }
    let frames = crate::loader::Frames::new(size.div_ceil(4096)).ok_or(Error::OutOfMemory)?;
    let loader = unsafe { core::slice::from_raw_parts_mut(frames.base() as *mut u8, size) };
    if diskfs::read_image(EFI_SOURCE, loader)? != size || !loader.starts_with(b"MZ") {
        return Err(Error::InvalidKernel);
    }
    let mut markers = loader.windows(32).enumerate().filter(|(_, bytes)| {
        &bytes[..16] == TARGET_MARKER && bytes[16..].iter().all(|&byte| byte == 0xa5)
    });
    let (offset, _) = markers.next().ok_or(Error::InvalidKernel)?;
    if markers.next().is_some() { return Err(Error::InvalidKernel); }
    Ok((frames, size, offset))
}

#[inline(never)]
fn stage_efi() -> Result<EfiPayload> {
    let (frames, size, offset) = stage_loader()?;
    let mut apps = StagedApps::new()?;
    collect_apps(apps.entries_mut())?;
    if !apps.entries().iter().flatten().any(|app| app.frames.is_some()) { return Err(Error::InvalidApplication); }
    Ok(EfiPayload { frames, size, offset, apps })
}

fn copy_efi_install(data: crate::fat32::Fat32<'_>, efi: EfiVolume<'_>,
    apps: &[Option<AppCopy>; 64], loader: &[u8], progress: &mut impl FnMut(usize, usize)) -> Result<()>
{
    let total = apps.iter().flatten().count() + 1;
    progress(0, total);
    write_fat32_apps(&data, apps, |index| progress(index, total))?;
    // Publish bootability last, after the app volume is ready.
    efi.publish(loader)?;
    progress(total, total);
    Ok(())
}

fn write_fat32_apps(data: &crate::fat32::Fat32<'_>, apps: &[Option<AppCopy>; 64],
    mut item_written: impl FnMut(usize)) -> Result<()>
{
    for (index, app) in apps.iter().flatten().enumerate() {
        let mut encoded = [0; 105];
        let used = app.path.encode(&mut encoded);
        let path = core::str::from_utf8(&encoded[..used]).map_err(|_| Error::InvalidName)?;
        if let Some(frames) = &app.frames {
            let bytes = unsafe { core::slice::from_raw_parts(frames.base() as *const u8, app.size) };
            data.save_image(path, bytes)?;
        } else {
            match data.mkdir(path) { Ok(()) | Err(Error::Exists) => (), Err(error) => return Err(error) }
        }
        item_written(index + 1);
    }
    Ok(())
}

#[derive(Clone, Copy, Default)]
pub(crate) struct UpdateOptions {
    pub update: bool,
    pub rollback: bool,
}

fn installed_loader(efi: &EfiVolume<'_>, path: &str, matches_target: impl Fn(&[u8; 16]) -> bool)
    -> Result<(crate::loader::Frames, usize, [u8; 16])>
{
    let size = efi.file_size(path)?;
    if !(32..=crate::stream_protocol::MAX_FILE).contains(&size) { return Err(Error::InvalidKernel); }
    let frames = crate::loader::Frames::new(size.div_ceil(4096)).ok_or(Error::OutOfMemory)?;
    let bytes = unsafe { core::slice::from_raw_parts_mut(frames.base() as *mut u8, size) };
    if efi.read_image(path, bytes)? != size || !bytes.starts_with(b"MZ") {
        return Err(Error::InvalidKernel);
    }
    // The embedded kernel can contain the marker literal as well. Only a
    // marker followed by an eligible partition ID identifies the loader target.
    let mut markers = bytes.windows(32).filter_map(|entry| {
        if &entry[..16] != TARGET_MARKER { return None; }
        let id: [u8; 16] = entry[16..].try_into().unwrap();
        (id != [0; 16] && matches_target(&id)).then_some(id)
    });
    let id = markers.next().ok_or(Error::InvalidKernel)?;
    if markers.next().is_some() { return Err(Error::InvalidKernel); }
    Ok((frames, size, id))
}

fn load_installed_loader(efi: &EfiVolume<'_>, path: &str, id: [u8; 16])
    -> Result<(crate::loader::Frames, usize)>
{
    let (frames, size, _) = installed_loader(efi, path, |target| *target == id)?;
    Ok((frames, size))
}

pub(crate) fn find_installed_partition(number: usize, layout: &crate::fat32::gpt::Table)
    -> Result<InstallPreview>
{
    use crate::fat32::gpt::{self, Kind};
    let mut partitions = layout.iter().flatten().filter(|entry| entry.kind == Kind::Efi);
    let esp = *partitions.next().ok_or(Error::NotFound)?;
    if partitions.next().is_some() { return Err(Error::InvalidVolume); }
    diskfs::with_installer_drive(number, |device| {
        let bios = PartitionDevice { device, partition: esp };
        let efi = EfiVolume::open(&bios)?;
        let matches_target = |id: &[u8; 16]| layout.iter().flatten()
            .any(|entry| entry.kind == Kind::Data && entry.id == *id);
        let (_, _, id) = match installed_loader(&efi, EFI_DEST, matches_target) {
            Err(Error::NotFound) => installed_loader(&efi, EFI_PREVIOUS, matches_target)?,
            result => result?,
        };
        let mut matches = layout.iter().flatten().filter(|entry| entry.id == id);
        let data = *matches.next().ok_or(Error::NotFound)?;
        if data.kind != Kind::Data || matches.next().is_some() { return Err(Error::InvalidVolume); }
        let plan = gpt::preview_install(device, data)?;
        if plan.efi != Some(esp) { return Err(Error::DiskChanged); }
        Ok(plan)
    })
}

pub(crate) fn kernel_update_options(number: usize, plan: InstallPreview) -> UpdateOptions {
    with_partition_install(number, plan, |data, efi| {
        data.is_directory("/APPS")?;
        let active = load_installed_loader(&efi, EFI_DEST, plan.data.id).map(|_| ());
        let backup = load_installed_loader(&efi, EFI_PREVIOUS, plan.data.id).map(|_| ());
        let update = has_efi_loader() && update::can_stage(&data) && active.is_ok()
            && matches!(backup, Ok(()) | Err(Error::NotFound));
        let rollback = backup.is_ok() && matches!(active, Ok(()) | Err(Error::NotFound));
        Ok(UpdateOptions { update, rollback })
    }).unwrap_or_default()
}

fn save_loader_checked(efi: &EfiVolume<'_>, path: &str, bytes: &[u8], scratch: &mut [u8]) -> Result<()> {
    efi.save_image(path, bytes)?;
    if efi.read_image(path, scratch)? != bytes.len() || scratch[..bytes.len()] != *bytes {
        return Err(Error::Io);
    }
    Ok(())
}

#[inline(never)]
pub(crate) fn change_kernel(number: usize, plan: InstallPreview, rollback: bool,
    mut progress: impl FnMut(usize, usize)) -> Result<()>
{
    let mut staged = if rollback { None } else { Some(stage_efi()?) };
    with_partition_install(number, plan, |data, efi| {
        data.is_directory("/APPS")?;
        let source = if rollback { EFI_PREVIOUS } else { EFI_DEST };
        let (old_frames, old_size) = load_installed_loader(&efi, source, plan.data.id)?;
        if rollback {
            match load_installed_loader(&efi, EFI_DEST, plan.data.id) {
                Ok(_) | Err(Error::NotFound) => (),
                Err(error) => return Err(error),
            }
        }
        let old = unsafe { core::slice::from_raw_parts(old_frames.base() as *const u8, old_size) };
        let scratch_size = crate::stream_protocol::MAX_FILE;
        let scratch_frames = crate::loader::Frames::new(scratch_size.div_ceil(4096)).ok_or(Error::OutOfMemory)?;
        let scratch = unsafe { core::slice::from_raw_parts_mut(scratch_frames.base() as *mut u8, scratch_size) };
        progress(0, 2);
        if let Some(payload) = &mut staged {
            if !update::can_stage(&data) { return Err(Error::Exists); }
            // Never replace a foreign file at the backup path.
            match load_installed_loader(&efi, EFI_PREVIOUS, plan.data.id) {
                Ok(_) | Err(Error::NotFound) => (),
                Err(error) => return Err(error),
            }
            save_loader_checked(&efi, EFI_PREVIOUS, old, scratch)?;
            let changed = update::backup(&data, payload.apps.entries(), scratch)?;
            update::apply(&data, payload.apps.entries(), changed)?;
            progress(1, 2);
            let loader = patch_loader(&mut payload.frames, payload.size, payload.offset, plan.data.id);
            if loader != old { save_loader_checked(&efi, EFI_DEST, loader, scratch)?; }
        } else {
            update::restore(&data, scratch)?;
            progress(1, 2);
            save_loader_checked(&efi, EFI_DEST, old, scratch)?;
            update::cleanup_after_rollback(&data)?;
        }
        progress(2, 2);
        Ok(())
    })
}
