#[path = "mounted_volumes.rs"]
mod volumes;
pub(crate) use volumes::usb_mounted;
pub(crate) fn attach_usb_volume() -> Result<()> { volumes::attach_usb(0) }
pub(crate) fn detach_usb_volume(owner: Option<usize>) {
    let removed = volumes::detach_usb(owner);
    crate::file_clipboard::detach_usb(removed);
}
pub(crate) fn usb_owner_for_letter(letter: u8) -> Result<usize> {
    let mut owner = None;
    list_mounted_volumes(|name, assigned| {
        if assigned == letter { owner = volumes::usb_owner(name); }
    })?;
    owner.ok_or(Error::NotFound)
}
pub(crate) fn attach_automatic_usb_volume(owner: usize) -> Result<()> {
    if live_boot() { refuse_boot_alias(&crate::xhci::USB_DISKS[owner])?; }
    volumes::attach_usb(owner)
}
// Mounted volume and RAM fallback. Serialized kernel access; no filesystem calls in IRQs.
use crate::{
    ata::AtaDisk,
    blockdev::BlockDevice,
    fat16::{self, Error, Fat16, FormatPlan, Result, MAX_FILE_SIZE},
    println, vfs,
};
use core::sync::atomic::{AtomicBool, Ordering};
static IDE_DISK: AtaDisk = AtaDisk::new(0);
static mut SATA_DISK: Option<crate::ahci_check::Disk> = None;
#[cfg(feature = "live")]
static mut LIVE_DISK: Option<(crate::blockdev::RamDisk, Option<crate::loader::Frames>)> = None;
#[cfg(feature = "live")]
static mut BIOS_LIVE: bool = false;
static SETUP_WRITES: AtomicBool = AtomicBool::new(false);

pub(crate) fn live_boot() -> bool {
    #[cfg(feature = "live")]
    {
        (unsafe { BIOS_LIVE }) || crate::multiboot::efi_handoff().is_some_and(|handoff| handoff[1] != 0)
    }
    #[cfg(not(feature = "live"))]
    false
}

pub(crate) fn boot_menu() -> bool {
    let mut mode = [0; 4];
    live_boot() && file_size("/SETUP.CFG") == Ok(mode.len())
        && read_at("/SETUP.CFG", 0, &mut mode) == Ok(mode.len()) && &mode == b"menu"
}

pub(crate) fn native_writes_allowed() -> bool {
    !live_boot() || SETUP_WRITES.load(Ordering::Relaxed)
}

// No apps or filesystem worker run on the physical setup screen.
pub(crate) fn with_setup_writes<T>(run: impl FnOnce() -> Result<T>) -> Result<T> {
    assert!(!SETUP_WRITES.swap(true, Ordering::Relaxed));
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) { SETUP_WRITES.store(false, Ordering::Relaxed); }
    }
    let _restore = Restore;
    run()
}

#[cfg(feature = "live")]
fn load_live() -> Result<()> {
    const BYTES: usize = 16 * 1024 * 1024;
    if let Some([disk, bytes, ..]) = crate::multiboot::efi_handoff() {
        if disk == 0 || bytes as usize != BYTES || disk.checked_add(bytes).is_none() { return Err(Error::Io); }
        let data = unsafe { core::slice::from_raw_parts_mut(disk as *mut u8, BYTES) };
        unsafe { LIVE_DISK = Some((crate::blockdev::RamDisk::new(data, 512), None)); }
        mount()?;
        crate::debug::write_str("Live: UEFI RAM volume ready\n");
        return Ok(());
    }
    let source = &crate::bios_disk::BOOT;
    if !source.init() || source.block_count() < (BYTES / 512) as u32 { return Err(Error::Io); }
    let frames = crate::loader::Frames::new(BYTES / 4096).ok_or(Error::OutOfMemory)?;
    let data = unsafe { core::slice::from_raw_parts_mut(frames.base() as *mut u8, BYTES) };
    if !source.copy_image(data) { return Err(Error::Io); }
    unsafe { LIVE_DISK = Some((crate::blockdev::RamDisk::new(data, 512), Some(frames))); }
    mount()?;
    crate::debug::write_str("Live: RAM volume ready\n");
    Ok(())
}

pub(crate) fn device() -> &'static dyn BlockDevice {
    match unsafe { (&*core::ptr::addr_of!(SATA_DISK)).as_ref() } {
        Some(disk) => disk,
        None => &IDE_DISK,
    }
}

pub fn sata_selected() -> bool {
    unsafe { (&*core::ptr::addr_of!(SATA_DISK)).is_some() }
}

#[derive(Clone, Copy)]
enum Interface {
    Ide(crate::pci::IdeChannel),
    Sata(crate::hardware_model::Device, usize),
}
static mut SELECTED: Option<crate::disk_target::Target> = None;
static mut BOOT_SELECTED:bool=false;
pub fn boot_selected()->bool {unsafe {*core::ptr::addr_of!(BOOT_SELECTED)}}
#[derive(Clone, Copy)]
enum Volume<'a> {
    Fat16(Fat16<'a>),
    Fat32(crate::fat32::Fat32<'a>),
}
macro_rules! volume_reads {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $result:ty;)*) => {$(
        fn $name(&self, $($arg: $ty),*) -> Result<$result> {
            match self {
                Self::Fat16(fs) => fs.$name($($arg),*),
                Self::Fat32(fs) => fs.$name($($arg),*),
            }
        }
    )*};
}
macro_rules! volume_writes {
    ($($name:ident($($arg:ident: $ty:ty),*);)*) => {$(
        fn $name(&self, $($arg: $ty),*) -> Result<()> {
            match self {
                Self::Fat16(fs) => fs.$name($($arg),*),
                Self::Fat32(fs) => fs.$name($($arg),*),
            }
        }
    )*};
}
impl<'a> Volume<'a> {
    fn new(device: &'a dyn BlockDevice) -> Result<Self> {
        match Fat16::new(device) {
            Ok(fs) => Ok(Self::Fat16(fs)),
            Err(Error::InvalidVolume) => crate::fat32::Fat32::new(device).map(Self::Fat32),
            Err(error) => Err(error),
        }
    }
    fn start_sector(&self) -> u32 {
        match self { Self::Fat16(fs) => fs.start_sector(), Self::Fat32(fs) => fs.start }
    }
    fn label(&self) -> &'static str {
        match self { Self::Fat16(_) => "FAT16", Self::Fat32(fs) if fs.gpt => "GPT FAT32 (read-only)", Self::Fat32(_) => "FAT32" }
    }
    fn list_entries(&self, path: &str, visit: impl FnMut(&[u8; 11], usize, bool)) -> Result<()> {
        match self { Self::Fat16(fs) => fs.list_entries(path, visit), Self::Fat32(fs) => fs.list_entries(path, visit) }
    }
    fn read(&self, path: &str, output: &mut [u8; MAX_FILE_SIZE]) -> Result<usize> {
        match self { Self::Fat16(fs) => fs.read(path, output), Self::Fat32(fs) => fs.read(path, 0, output, MAX_FILE_SIZE, true) }
    }
    fn read_program(&self, path: &str, output: &mut [u8]) -> Result<usize> {
        match self { Self::Fat16(fs) => fs.read_program(path, output), Self::Fat32(fs) => fs.read(path, 0, output, fat16::MAX_PROGRAM_SIZE, true) }
    }
    fn read_image(&self, path: &str, output: &mut [u8]) -> Result<usize> {
        match self { Self::Fat16(fs) => fs.read_image(path, output), Self::Fat32(fs) => fs.read(path, 0, output, crate::stream_protocol::MAX_FILE, true) }
    }
    volume_reads! {
        is_directory(path: &str) -> ();
        file_size(path: &str) -> usize;
        read_at(path: &str, offset: u32, output: &mut [u8]) -> usize;
    }
    volume_writes! {
        create(path: &str);
        delete(path: &str);
        rename(source: &str, destination: &str);
        transfer_tree(source: &str, destination: &str, moving: bool, buffer: &mut [u8]);
        write(path: &str, data: &[u8]);
        save_large(path: &str, data: &[u8]);
        save_image(path: &str, data: &[u8]);
    }
    fn mkdir(&self, path: &str) -> Result<()> {
        match self { Self::Fat16(fs) => fs.mkdir(path), Self::Fat32(fs) => fs.mkdir(path) }
    }
    fn rmdir(&self, path: &str) -> Result<()> {
        match self { Self::Fat16(fs) => fs.rmdir(path), Self::Fat32(fs) => fs.rmdir(path) }
    }
    fn write_at(&self, path: &str, offset: u32, data: &[u8]) -> Result<()> {
        match self { Self::Fat16(fs) => fs.write_at(path, offset, data), Self::Fat32(_) => Err(Error::ReadOnly) }
    }
    fn resize_file(&self, path: &str, length: u32) -> Result<()> {
        match self { Self::Fat16(fs) => fs.resize_file(path, length), Self::Fat32(_) => Err(Error::ReadOnly) }
    }
}

static mut MOUNTED: Option<Volume<'static>> = None;
static mut FORMAT_PENDING: Option<FormatPlan> = None;
static mut VOLUME_EPOCH:u32=1;
pub(crate) fn allocation_table() -> Option<(&'static dyn BlockDevice,u32,u32,u32,usize)> {
    match unsafe {MOUNTED}? {
        Volume::Fat16(fs)=>Some(fs.allocation_table()),
        Volume::Fat32(fs)=>Some(fs.allocation_table()),
    }
}
pub fn volume_epoch()->u32 {unsafe {VOLUME_EPOCH}}
static mut CWD: crate::fs_path::Path = crate::fs_path::Path::ROOT;
#[derive(Clone,Copy)]
struct Drive {target:crate::disk_target::Target,interface:Interface,model:[u8;40],sectors:u32,fat:Option<&'static str>,apps:bool}
static mut DRIVES:[Option<Drive>;16]=[None;16];
static mut DISCOVERED:bool=false;
fn discover() {
    if unsafe {DISCOVERED} {return;}
    let mut drives=[None;16];let mut count=0;let mut ide=false;
    let mut probe=|target:crate::disk_target::Target,channel:crate::pci::IdeChannel| {
        if count==16 || drives[..count].iter().flatten().any(|d:&Drive|matches!(d.interface, Interface::Ide(c) if c==channel)&&d.target.drive()==target.drive()) {return;}
        let disk=AtaDisk::at(channel,target.drive());
        if disk.init() {
            let fs=Volume::new(&disk).ok();
            drives[count]=Some(Drive{target,interface:Interface::Ide(channel),model:disk.model_name(),sectors:disk.block_count(),fat:fs.as_ref().map(Volume::label),apps:fs.is_some_and(|fs|fs.is_directory("/APPS").is_ok())});
            count+=1;
        }
    };
    crate::pci::for_each_storage(|c| {
        if c.subclass!=1 {return;} ide=true;
        for secondary in [false,true] {if let Some(channel)=crate::pci::ide_channel(c.interface,c.command,c.bars,secondary) {
            for slave in [false,true] {probe(crate::disk_target::Target{bdf:(c.bus as u32)<<16|(c.slot as u32)<<8|c.function as u32,
                id:(c.device as u32)<<16|c.vendor as u32,position:secondary as u8|(slave as u8)<<1},channel);}
        }}
    });
    if !ide {for secondary in [false,true] {for slave in [false,true] {probe(crate::disk_target::Target::legacy(secondary,slave),
        if secondary {crate::pci::IdeChannel::SECONDARY}else{crate::pci::IdeChannel::PRIMARY});}}}
    for (device, port) in crate::hardware::sata_devices() {
        if count == drives.len() { break; }
        let Some(disk) = crate::ahci_check::Disk::probe(device, port) else { continue };
        let fs = Volume::new(&disk).ok();
        let target = crate::disk_target::Target {
            bdf: (u32::from(device.bus) << 16) | (u32::from(device.slot) << 8) | u32::from(device.function),
            id: (u32::from(device.device) << 16) | u32::from(device.vendor),
            position: 0x80 | port as u8,
        };
        drives[count] = Some(Drive {
            target, interface: Interface::Sata(device, port), model: disk.geometry.model,
            sectors: disk.block_count(), fat: fs.as_ref().map(Volume::label),
            apps: fs.is_some_and(|fs| fs.is_directory("/APPS").is_ok()),
        });
        count += 1;
    }
    unsafe {DRIVES=drives;DISCOVERED=true;}
}
pub fn list_drives() {
    if live_boot() { println!("Drive 0: Live RAM session. Changes disappear after reboot."); return; }
    if crate::multiboot::efi_data_partition().is_some() {
        println!("Drive 0: Installed UEFI FAT32 system volume.");
        return;
    }
    discover();let drives=unsafe {*core::ptr::addr_of!(DRIVES)};
    println!("Available drives (use NUMBER to open):");
    if crate::bios_disk::BOOT.init() {
        println!("  0: BIOS boot drive - {} MiB{}",crate::bios_disk::BOOT.block_count()/2048,if boot_selected() {" [selected]"}else{""});
    }
    for (index,drive) in drives.iter().enumerate() {if let Some(drive)=drive {
        println!("  {}: {} - {} MiB {}{}",index+1,core::str::from_utf8(&drive.model).unwrap_or("ATA disk").trim(),drive.sectors/2048,
            drive.fat.unwrap_or("unformatted/unsupported"),if !boot_selected()&&target().ok()==Some(drive.target) {" [selected]"}else{""});
    }}
    if drives[0].is_none() {println!("No supported IDE or SATA drives found.");}
}
pub(crate) fn installer_drives() -> [Option<([u8; 40], u32)>; 16] {
    discover();
    unsafe { DRIVES }.map(|entry| {
        let drive = entry?;
        let eligible = match drive.interface {
            Interface::Ide(channel) => {
                let disk = AtaDisk::at(channel, drive.target.drive());
                disk.init() && refuse_boot_alias(&disk).is_ok()
            }
            Interface::Sata(controller, port) => crate::ahci_check::Disk::probe(controller, port)
                .is_some_and(|disk| refuse_boot_alias(&disk).is_ok()),
        };
        eligible.then_some((drive.model, drive.sectors))
    })
}
// Inspect without changing the mounted installation source.
pub(crate) fn installer_partitions(number: usize) -> Result<Option<crate::fat32::gpt::Table>> {
    with_installer_drive(number, |device| {
        let mbr = crate::fat32::sector(device, 0)?;
        if fat16::protective_mbr(&mbr) {
            return crate::fat32::gpt::table(device).map(Some);
        }
        Ok(None)
    })
}

pub(crate) fn installer_partition_plan(number: usize, target: crate::fat32::gpt::Partition)
    -> Result<crate::fat32::gpt::InstallPreview>
{
    with_installer_drive(number, |device| crate::fat32::gpt::preview_install(device, target))
}

pub(crate) fn with_installer_drive<T>(number: usize, inspect: impl FnOnce(&dyn BlockDevice) -> Result<T>) -> Result<T> {
    discover();
    let drive = unsafe { DRIVES }.get(number.checked_sub(1).ok_or(Error::NotFound)?)
        .copied().flatten().ok_or(Error::NotFound)?;
    match drive.interface {
        Interface::Ide(channel) => {
            let disk = AtaDisk::at(channel, drive.target.drive());
            if !disk.init() { return Err(Error::Io); }
            refuse_boot_alias(&disk)?;
            inspect(&disk)
        }
        Interface::Sata(controller, port) => {
            let disk = crate::ahci_check::Disk::probe(controller, port).ok_or(Error::Io)?;
            refuse_boot_alias(&disk)?;
            inspect(&disk)
        }
    }
}
pub fn use_drive(number:usize,mount_it:bool)->Result<()> {
    if crate::multiboot::efi_data_partition().is_some() {
        return if number == 0 && mount_it { mount().map(|_| ()) } else { Err(Error::FirmwareDestination) };
    }
    if live_boot() {
        return if number == 0 && mount_it { mount().map(|_| ()) } else { Err(Error::ReadOnly) };
    }
    if number==0 {
        if !mount_it {return Err(Error::FirmwareDestination);}
        if !crate::bios_disk::BOOT.init() {return Err(Error::Io);}
        Volume::new(&crate::bios_disk::BOOT)?;unmount()?;
        unsafe {BOOT_SELECTED=true;}
        mount()?;println!("Drive 0 ready: BIOS boot filesystem (persistent).");crate::system_sounds::play(crate::system_sounds::Event::Connect);return Ok(());
    }
    select_native_drive(number, mount_it)
}

pub(crate) fn select_install_drive(number: usize) -> Result<()> {
    if boot_menu() { select_native_drive(number, false) } else { use_drive(number, false) }
}

fn select_native_drive(number: usize, mount_it: bool) -> Result<()> {
    discover();
    let drive=number.checked_sub(1).and_then(|i|unsafe {(*core::ptr::addr_of!(DRIVES)).get(i).copied().flatten()}).ok_or(Error::NotFound)?;
    // Verify the new disk/filesystem before detaching the current one.
    match drive.interface {
        Interface::Ide(channel) => {
            let candidate = AtaDisk::at(channel, drive.target.drive());
            if !candidate.init() { return Err(Error::Io); }
            if mount_it { Volume::new(&candidate)?; }
            else { refuse_boot_alias(&candidate)?; }
            unmount()?;
            IDE_DISK.adopt(&candidate);
            unsafe { SATA_DISK = None; }
        }
        Interface::Sata(controller, port) => {
            let candidate = crate::ahci_check::Disk::probe(controller, port).ok_or(Error::Io)?;
            if mount_it { Volume::new(&candidate)?; }
            else { refuse_boot_alias(&candidate)?; }
            unmount()?;
            unsafe { SATA_DISK = Some(candidate); }
        }
    }
    unsafe { SELECTED = Some(drive.target); BOOT_SELECTED = false; }
    if mount_it {mount()?;println!("Drive {} ready. {}", number, match unsafe { MOUNTED } { Some(Volume::Fat32(fs)) if fs.gpt => "GPT FAT32 is read-only.", Some(Volume::Fat32(_)) => "FAT32 file writes enabled.", _ => "Files are persistent." });crate::system_sounds::play(crate::system_sounds::Event::Connect);}
    else {println!("Selected drive {}.",number);}
    Ok(())
}
fn mount_efi_system(id: [u8; 16]) -> Result<()> {
    let mut found = None;
    for (controller, port) in crate::hardware::sata_devices() {
        let Some(disk) = crate::ahci_check::Disk::probe(controller, port) else { continue; };
        match crate::fat32::gpt::installed(&disk, id) {
            Ok(Some(_)) if found.is_some() => return Err(Error::Corrupt),
            Ok(Some(_)) => found = Some(disk),
            Ok(None) | Err(Error::InvalidVolume | Error::Io) => (),
            Err(error) => return Err(error),
        }
    }
    let disk = found.ok_or(Error::NotFound)?;
    unsafe { SATA_DISK = Some(disk); }
    if let Err(error) = mount() {
        unsafe { SATA_DISK = None; }
        return Err(error);
    }
    crate::debug::write_str("UEFI: persistent FAT32 system volume ready\n");
    Ok(())
}

pub fn startup_mount() {
    #[cfg(feature = "live")]
    if crate::bios::available() && crate::bios_disk::BOOT.init() {
        let mut marker = [0; 4];
        let live = Fat16::new(&crate::bios_disk::BOOT).is_ok_and(|volume| {
            volume.file_size("/LIVE.CFG") == Ok(marker.len())
                && volume.read_at("/LIVE.CFG", 0, &mut marker) == Ok(marker.len())
                && &marker == b"live"
        });
        unsafe { BIOS_LIVE = live; }
    }
    if crate::multiboot::efi_handoff().is_some() && !live_boot() {
        if let Some(id) = crate::multiboot::efi_data_partition() {
            if let Err(error) = mount_efi_system(id) {
                crate::debug::write_fmt(format_args!("UEFI system volume unavailable: {}\n", error.message()));
                println!("UEFI system volume unavailable: {}", error.message());
            }
        }
        return;
    }
    #[cfg(feature = "live")]
    if live_boot() {
        if let Err(error) = load_live() { println!("Live session could not load: {}", error.message()); }
        return;
    }
    if crate::bios::available() {
        unsafe {BOOT_SELECTED=true;}
        if let Err(error)=use_drive(0,true) {println!("Boot filesystem unavailable: {}. Use disks and use NUMBER to choose another drive.",error.message());}
        if is_mounted() {
            if let Some(target) = crate::multiboot::disk_target().filter(|t| t.sata_port().is_some()) {
                let mut boot_sector = [0; 512];
                if crate::bios_disk::BOOT.read_block(0, &mut boot_sector) {
                    if let Some((controller, port)) = sata_target(target) {
                        if let Some(candidate) = crate::ahci_check::Disk::probe(controller, port) {
                            let mut sector = [0; 512];
                            if candidate.read_block(0, &mut sector) && sector == boot_sector
                                && Volume::new(&candidate).is_ok() && unmount().is_ok()
                            {
                                unsafe { SATA_DISK = Some(candidate); BOOT_SELECTED = false; }
                                if mount().is_ok() {
                                    println!("System drive ready: native AHCI.");
                                    return;
                                }
                                unsafe { BOOT_SELECTED = true; }
                                let _ = mount();
                            }
                        }
                    }
                }
            }
        }
        return;
    }
    if crate::multiboot::disk_target().is_some() {
        match mount() {Ok(_)=>{println!("System drive ready. Type apps or edit FILE.");return;},Err(_)=>{}}
        // Never silently substitute another drive for a remembered installed target.
        println!("System drive unavailable. Use disks, then use NUMBER.");return;
    }
    discover();let drives=unsafe {*core::ptr::addr_of!(DRIVES)};
    let app_drives=drives.iter().flatten().filter(|d|d.apps).count();
    let fat_drives=drives.iter().flatten().filter(|d|d.fat.is_some()).count();
    let choice=drives.iter().position(|d|d.is_some_and(|d|if app_drives==1 {d.apps}else{app_drives==0&&fat_drives==1&&d.fat.is_some()}));
    if let Some(index)=choice {if use_drive(index+1,true).is_ok() {return;}}
    println!("Use disks, then use NUMBER to open a drive. No drive was formatted.");
}
fn reset_directory() {
    volumes::reset();
    unsafe {
        VOLUME_EPOCH=VOLUME_EPOCH.wrapping_add(1).max(1);
        *core::ptr::addr_of_mut!(CWD) = crate::fs_path::Path::ROOT;
    }
}
fn resolve_path(text: &str, base: &crate::fs_path::Path) -> Result<crate::fs_path::Path> {
    use crate::fs_path::{Path, MAX_DEPTH};
    let [letter, b':', ..] = text.as_bytes() else { return Path::parse(text, base); };
    let letter = letter.to_ascii_uppercase();
    let tail = &text[2..];
    if !letter.is_ascii_uppercase() || (!tail.is_empty() && !tail.starts_with(['/', '\\'])) {
        return Err(Error::InvalidName);
    }
    // Normalize within the selected drive before adding its internal prefix.
    let inside = Path::parse(tail, &Path::ROOT)?;
    if letter == b'A' { return Ok(inside); }
    let mut name = None;
    list_mounted_volumes(|entry, assigned| {
        if assigned == letter { name = Some(*entry); }
    })?;
    let name = name.ok_or(Error::NotFound)?;
    if inside.depth > MAX_DEPTH - 2 { return Err(Error::PathTooDeep); }
    let mut path = Path::ROOT;
    path.names[0] = *b"VOLUMES    ";
    path.names[1] = name;
    path.names[2..2 + inside.depth].copy_from_slice(&inside.names[..inside.depth]);
    path.depth = inside.depth + 2;
    Ok(path)
}
fn absolute(text: &str, buffer: &mut [u8; crate::fs_path::MAX_PATH]) -> Result<usize> {
    Ok(resolve_path(text, &directory())?.encode(buffer))
}
// Dispatcher-only snapshots; paths were already checked by cd/normalization.
pub(crate) fn directory()->crate::fs_path::Path {unsafe {*core::ptr::addr_of!(CWD)}}
pub(crate) fn set_directory(path:crate::fs_path::Path) {unsafe {*core::ptr::addr_of_mut!(CWD)=path;}}
pub fn pwd(buffer: &mut [u8; crate::fs_path::MAX_PATH]) -> usize {
    unsafe { (*core::ptr::addr_of!(CWD)).encode(buffer) }
}
pub fn cd(text: &str) -> Result<()> {
    let base = unsafe { *core::ptr::addr_of!(CWD) };
    let path = resolve_path(text, &base)?;
    let mut buffer = [0; crate::fs_path::MAX_PATH];
    let length = path.encode(&mut buffer);
    let name = core::str::from_utf8(&buffer[..length]).unwrap();
    if let Some(result) = volumes::directory(name) {
        result?;
    } else {
        let result = match unsafe { &*core::ptr::addr_of!(MOUNTED) } {
            Some(fs) => fs.is_directory(name),
            None => vfs::is_directory(name),
        };
        finish(result)?;
    }
    unsafe {
        *core::ptr::addr_of_mut!(CWD) = path;
    }
    Ok(())
}
pub fn target() -> Result<crate::disk_target::Target> {
    unsafe { *core::ptr::addr_of!(SELECTED) }
        .or_else(crate::pci::default_target)
        .ok_or(Error::Io)
}
pub fn restore_boot_target() {
    if let Some(target) = crate::multiboot::disk_target() {
        unsafe {
            *core::ptr::addr_of_mut!(SELECTED) = Some(target);
        }
    }
}
fn sata_target(target: crate::disk_target::Target) -> Option<(crate::hardware_model::Device, usize)> {
    let port = usize::from(target.sata_port()?);
    crate::hardware::sata_devices().find(|(d, p)| {
        *p == port
            && target.bdf == (u32::from(d.bus) << 16 | u32::from(d.slot) << 8 | u32::from(d.function))
            && target.id == (u32::from(d.device) << 16 | u32::from(d.vendor))
    })
}

pub fn init_disk() -> Result<()> {
    if live_boot() { return Err(Error::ReadOnly); }
    init_selected_disk()
}

pub(crate) fn init_install_disk() -> Result<()> {
    let selected = unsafe { *core::ptr::addr_of!(SELECTED) };
    if live_boot() && (is_mounted() || selected.is_none()) { return Err(Error::ReadOnly); }
    init_selected_disk()
}

fn init_selected_disk() -> Result<()> {
    let selected = match target() {
        Ok(target) => target,
        Err(error) => {
            IDE_DISK.unavailable();
            return Err(error);
        }
    };
    if let Some(port) = selected.sata_port() {
        if sata_selected() { return Ok(()); }
        let (controller, _) = sata_target(selected).ok_or(Error::Io)?;
        let disk = crate::ahci_check::Disk::probe(controller, usize::from(port)).ok_or(Error::Io)?;
        unsafe { SATA_DISK = Some(disk); }
        return Ok(());
    }
    let Some(channel) = crate::pci::target_channel(selected) else {
        IDE_DISK.unavailable();
        return Err(Error::Io);
    };
    IDE_DISK.configure(channel, selected.drive());
    if IDE_DISK.init() {
        Ok(())
    } else {
        Err(Error::Io)
    }
}
pub fn report_target() {
    if boot_selected() {println!("Selected: BIOS boot drive 0 (status {:02x})",crate::bios_disk::BOOT.status());return;}
    if let Ok(t) = target() {
        if let Some(port) = t.sata_port() {
            println!("Selected: AHCI {:02x}:{:02x}.{} port {}", t.bdf >> 16, (t.bdf >> 8) & 255, t.bdf & 255, port);
            return;
        }
        if t.bdf == u32::MAX {
            println!(
                "Selected: legacy {} {}",
                if t.secondary() {
                    "secondary"
                } else {
                    "primary"
                },
                if t.drive() == 0 { "master" } else { "slave" }
            );
        } else {
            println!(
                "Selected: PCI {:02x}:{:02x}.{} {} {}",
                t.bdf >> 16,
                (t.bdf >> 8) & 255,
                t.bdf & 255,
                if t.secondary() {
                    "secondary"
                } else {
                    "primary"
                },
                if t.drive() == 0 { "master" } else { "slave" }
            );
        }
    }
    IDE_DISK.report();
}
pub fn select_command(arguments: &str) {
    if crate::multiboot::efi_data_partition().is_some() {
        println!("UEFI uses the installed system partition.");
        return;
    }
    if live_boot() { println!("Physical drive selection is disabled in the Live session."); return; }
    if is_mounted() {
        println!("Unmount the filesystem before changing the disk target.");
        return;
    }
    let parts: [&str; 3] = {
        let mut words = arguments.split_whitespace();
        let (Some(a), Some(b), Some(c), None) =
            (words.next(), words.next(), words.next(), words.next())
        else {
            println!("Usage: disk select BB:DD.F|legacy primary|secondary master|slave");
            return;
        };
        [a, b, c]
    };
    let secondary = match parts[1] {
        "primary" => false,
        "secondary" => true,
        _ => {
            println!("Use primary or secondary.");
            return;
        }
    };
    let slave = match parts[2] {
        "master" => false,
        "slave" => true,
        _ => {
            println!("Use master or slave.");
            return;
        }
    };
    let t = if parts[0] == "legacy" {
        crate::disk_target::Target::legacy(secondary, slave)
    } else {
        let Some(bdf) = crate::disk_target::parse_bdf(parts[0]) else {
            println!("Invalid PCI address (example 00:1f.2).");
            return;
        };
        crate::disk_target::Target {
            bdf,
            id: crate::pci::read((bdf >> 16) as u8, (bdf >> 8) as u8, bdf as u8, 0),
            position: secondary as u8 | (slave as u8) << 1,
        }
    };
    let Some(channel) = crate::pci::target_channel(t) else {
        println!("Selection refused: unavailable PCI IDE channel. Previous target unchanged.");
        return;
    };
    let candidate = AtaDisk::at(channel, t.drive());
    if !candidate.init() {
        println!("Selection refused: disk did not identify. Previous target unchanged.");
        candidate.report();
        return;
    }
    unsafe {
        *core::ptr::addr_of_mut!(SELECTED) = Some(t);
        BOOT_SELECTED=false;
        SATA_DISK=None;
    }
    IDE_DISK.adopt(&candidate);
    println!("Disk target selected (no disk sectors written).");
    report_target();
}
pub fn cancel_format() {
    unsafe {
        *core::ptr::addr_of_mut!(FORMAT_PENDING) = None;
    }
}
pub fn refuse_sata_boot_target() -> Result<()> {
    if crate::multiboot::efi_data_partition().is_some() { return Err(Error::FirmwareDestination); }
    if sata_selected() { refuse_boot_alias(device()) } else { Ok(()) }
}

pub(crate) fn refuse_install_target() -> Result<()> {
    if live_boot() { refuse_boot_alias(device()) } else { refuse_sata_boot_target() }
}

fn refuse_boot_alias(candidate: &dyn BlockDevice) -> Result<()> {
    let mut boot = [0; 512];
    let mut selected = [0; 512];
    if crate::bios::available() {
        if !crate::bios_disk::BOOT.read_block(0, &mut boot) || !candidate.read_block(0, &mut selected) {
            return Err(Error::Io);
        }
        return if boot == selected { Err(Error::FirmwareDestination) } else { Ok(()) };
    }
    #[cfg(feature = "live")]
    if live_boot() {
        let (source, _) = unsafe { (&*core::ptr::addr_of!(LIVE_DISK)).as_ref() }.ok_or(Error::Io)?;
        if !source.read_block(0, &mut boot) || !candidate.read_block(0, &mut selected) { return Err(Error::Io); }
        // Hybrid media has an extra ESP entry after the first MBR partition.
        if boot[..462] == selected[..462] { return Err(Error::FirmwareDestination); }
    }
    Ok(())
}

pub fn prepare_format() -> Result<FormatPlan> {
    cancel_format();
    if boot_selected() {return Err(Error::FirmwareDestination);}
    if is_mounted() {
        return Err(Error::Mounted);
    }
    init_disk()?;
    refuse_sata_boot_target()?;
    crate::fat16::require_full_disk(device())?;
    let plan = FormatPlan::new(device().block_count())?;
    unsafe {
        *core::ptr::addr_of_mut!(FORMAT_PENDING) = Some(plan);
    }
    Ok(plan)
}
pub fn confirm_format() -> Result<()> {
    if boot_selected() {return Err(Error::FirmwareDestination);}
    let plan = unsafe { *core::ptr::addr_of!(FORMAT_PENDING) };
    cancel_format(); // Every attempt consumes the confirmation, including errors.
    let plan = plan.ok_or(Error::ConfirmationRequired)?;
    if is_mounted() {
        return Err(Error::Mounted);
    }
    init_disk()?;
    refuse_sata_boot_target()?;
    fat16::format_disk(device(), plan)
}
pub fn is_mounted() -> bool {
    unsafe { (&*core::ptr::addr_of!(MOUNTED)).is_some() }
}
pub fn mount() -> Result<u32> {
    if let Some(fs) = unsafe { &*core::ptr::addr_of!(MOUNTED) } {
        return Ok(fs.start_sector());
    }
    crate::bios_disk::invalidate_cache();
    #[cfg(feature = "live")]
    if live_boot() {
        let (disk, _) = unsafe { (&*core::ptr::addr_of!(LIVE_DISK)).as_ref() }.ok_or(Error::Io)?;
        let fs = Volume::new(disk)?;
        let start = fs.start_sector();
        unsafe { MOUNTED = Some(fs); }
        reset_directory();
        return Ok(start);
    }
    if let Some(id) = crate::multiboot::efi_data_partition() {
        if !sata_selected() { return Err(Error::InvalidVolume); }
        let fs = crate::fat32::gpt::installed(device(), id)?.ok_or(Error::NotFound)?;
        let start = fs.start;
        unsafe { MOUNTED = Some(Volume::Fat32(fs)); }
        reset_directory();
        return Ok(start);
    }
    let fs=if boot_selected() {
        if !crate::bios_disk::BOOT.init() {return Err(Error::Io);}
        Volume::new(&crate::bios_disk::BOOT)?
    }else{init_disk()?;Volume::new(device())?};
    let start = fs.start_sector();
    let has_apps=fs.is_directory("/APPS").is_ok();
    let selected=if boot_selected() {None}else{target().ok()};
    unsafe {
        *core::ptr::addr_of_mut!(MOUNTED) = Some(fs);
        for drive in (&mut *core::ptr::addr_of_mut!(DRIVES)).iter_mut().flatten() {
            if Some(drive.target)==selected {drive.fat=Some(fs.label());drive.apps=has_apps;}
        }
    }
    reset_directory();
    Ok(start)
}
pub fn sync()->Result<()> {if live_boot()||!is_mounted()||if boot_selected(){crate::bios_disk::BOOT.flush()}else{device().flush()}{Ok(())}else{Err(Error::Io)}}
pub fn unmount() -> Result<()> {
    let ok = sync().is_ok();
    crate::bios_disk::invalidate_cache();
    unsafe {
        *core::ptr::addr_of_mut!(MOUNTED) = None;
    }
    reset_directory();
    if ok {
        Ok(())
    } else {
        Err(Error::Io)
    }
}
fn finish<T>(result: Result<T>) -> Result<T> {
    if matches!(result, Err(Error::Io | Error::Corrupt)) && is_mounted() {
        unsafe {
            *core::ptr::addr_of_mut!(MOUNTED) = None;
        }
        println!("Disk filesystem detached after error; file commands now use RAM.");
        reset_directory();
    }
    result
}
pub fn create(name: &str) -> Result<()> {
    let mut buffer = [0; crate::fs_path::MAX_PATH];
    let length = absolute(name, &mut buffer)?;
    let name = core::str::from_utf8(&buffer[..length]).unwrap();
    if volumes::reserved(name) { return Err(Error::ReadOnly); }
    let result = match unsafe { &*core::ptr::addr_of!(MOUNTED) } {
        Some(fs) => fs.create(name),
        None => vfs::create(name),
    };
    finish(result)
}
pub fn write(name: &str, data: &[u8]) -> Result<()> {
    let mut buffer = [0; crate::fs_path::MAX_PATH];
    let length = absolute(name, &mut buffer)?;
    let name = core::str::from_utf8(&buffer[..length]).unwrap();
    if volumes::reserved(name) { return Err(Error::ReadOnly); }
    let result = match unsafe { &*core::ptr::addr_of!(MOUNTED) } {
        Some(fs) => fs.write(name, data),
        None => vfs::write(name, data),
    };
    finish(result)
}
pub fn delete(name: &str) -> Result<()> {
    let mut buffer = [0; crate::fs_path::MAX_PATH];
    let length = absolute(name, &mut buffer)?;
    let name = core::str::from_utf8(&buffer[..length]).unwrap();
    if volumes::reserved(name) { return Err(Error::ReadOnly); }
    let result = match unsafe { &*core::ptr::addr_of!(MOUNTED) } {
        Some(fs) => fs.delete(name),
        None => vfs::delete(name),
    };
    finish(result)
}
pub fn read(name: &str, output: &mut [u8; MAX_FILE_SIZE]) -> Result<usize> {
    let mut buffer = [0; crate::fs_path::MAX_PATH];
    let length = absolute(name, &mut buffer)?;
    let name = core::str::from_utf8(&buffer[..length]).unwrap();
    if let Some(result) = volumes::read(name, |fs, name| fs.read(name, output)) { return result; }
    let result = match unsafe { &*core::ptr::addr_of!(MOUNTED) } {
        Some(fs) => fs.read(name, output),
        None => vfs::read(name, output),
    };
    finish(result)
}
pub fn read_program(name: &str, output: &mut [u8]) -> Result<usize> {
    let mut buffer = [0; crate::fs_path::MAX_PATH];
    let length = absolute(name, &mut buffer)?;
    let name = core::str::from_utf8(&buffer[..length]).unwrap();
    if let Some(result) = volumes::read(name, |fs, name| fs.read_program(name, output)) { return result; }
    let result = match unsafe { &*core::ptr::addr_of!(MOUNTED) } {
        Some(fs) => fs.read_program(name, output),
        None => match output.get_mut(..MAX_FILE_SIZE) {
            Some(bytes) => vfs::read(name, bytes.try_into().unwrap()),
            None => Err(Error::TooLarge),
        },
    };
    finish(result)
}
pub fn mkdir(name: &str) -> Result<()> {
    let mut buffer = [0; crate::fs_path::MAX_PATH];
    let length = absolute(name, &mut buffer)?;
    let name = core::str::from_utf8(&buffer[..length]).unwrap();
    if volumes::reserved(name) { return Err(Error::ReadOnly); }
    let result = match unsafe { &*core::ptr::addr_of!(MOUNTED) } {
        Some(fs) => fs.mkdir(name),
        None => vfs::mkdir(name),
    };
    finish(result)
}
pub fn rmdir(name: &str) -> Result<()> {
    let base = unsafe { *core::ptr::addr_of!(CWD) };
    let path = resolve_path(name, &base)?;
    if path.contains(&base)||crate::multitask::directory_in_use(&path)||crate::pty::directory_in_use(&path) {
        return Err(Error::DirectoryBusy);
    }
    let mut buffer = [0; crate::fs_path::MAX_PATH];
    let length = path.encode(&mut buffer);
    let name = core::str::from_utf8(&buffer[..length]).unwrap();
    if volumes::reserved(name) { return Err(Error::ReadOnly); }
    let result = match unsafe { &*core::ptr::addr_of!(MOUNTED) } {
        Some(fs) => fs.rmdir(name),
        None => vfs::rmdir(name),
    };
    finish(result)
}
pub(crate) fn list_mounted_volumes(mut visit: impl FnMut(&[u8; 11], u8)) -> Result<()> {
    let mut next_internal = b'B';
    volumes::list("/VOLUMES", &mut |name, _, _| {
        let length = name.iter().position(|&byte| byte == b' ').unwrap_or(name.len());
        let letter = if let Some(slot) = crate::directory_protocol::usb_volume_index(&name[..length]) {
            // USB slots can have holes after removal. Keep their letter offsets.
            next_internal + slot as u8
        } else {
            let letter = next_internal;
            next_internal += 1;
            letter
        };
        visit(name, letter);
    }).unwrap_or(Ok(()))
}

pub fn list(path: &str, mut visit: impl FnMut(&[u8; 11], usize, bool)) -> Result<()> {
    list_with_options(path, true, &mut visit)
}

pub(crate) fn list_with_options(path: &str, include_volume_folder: bool, mut visit: impl FnMut(&[u8; 11], usize, bool)) -> Result<()> {
    let mut buffer = [0; crate::fs_path::MAX_PATH];
    let length = absolute(path, &mut buffer)?;
    let path = core::str::from_utf8(&buffer[..length]).unwrap();
    if let Some(result) = volumes::list(path, &mut visit) { return result; }
    let result = match unsafe { &*core::ptr::addr_of!(MOUNTED) } {
        Some(fs) => fs.list_entries(path, &mut visit),
        None => vfs::list_entries(path, &mut visit),
    };
    finish(result)?;
    if include_volume_folder { volumes::add_root(path, visit); }
    Ok(())
}

pub fn test() {
    if boot_selected() {
        report_target();let mut sector=[0;512];
        if crate::bios_disk::BOOT.read_block(0,&mut sector)&&sector[510..512]==[0x55,0xaa] {println!("Valid boot signature; BIOS boot filesystem is accessible.");}
        else {println!("BIOS boot-drive read failed: status {:02x}",crate::bios_disk::BOOT.status());}
        return;
    }
    // Do not re-identify a device beneath an active mounted filesystem.
    if !is_mounted() && init_disk().is_err() {
        println!("No ATA disk found (or device timed out).");
        IDE_DISK.report();
        println!("Run disk scan for PCI/controller and other drive positions.");
        return;
    }
    report_target();
    println!("Disk: {} sectors (512 bytes each)", device().block_count());
    let mut sector = [0; 512];
    if !device().read_block(0, &mut sector) {
        println!("Failed to read sector 0");
        return;
    }
    println!("Read sector 0 successfully");
    if sector[510..512] == [0x55, 0xaa] {
        println!("Valid boot signature");
    }
}

pub fn scan() {
    if is_mounted() {
        println!("Unmount the filesystem before scanning IDE channels.");
        return;
    }
    println!("IDE scan: IDENTIFY only; target is not changed.");
    let mut ide = 0;
    crate::pci::for_each_storage(|c| {
        println!(
            "PCI {:02x}:{:02x}.{} {:04x}:{:04x} class=01/{:02x} PI={:02x} cmd={:04x}",
            c.bus, c.slot, c.function, c.vendor, c.device, c.subclass, c.interface, c.command
        );
        if c.subclass != 1 {
            println!("  Not an IDE interface (AHCI/RAID are not supported).");
            return;
        }
        ide += 1;
        println!(
            "  BAR0..3 {:08x} {:08x} {:08x} {:08x}; map/pcs={:08x}",
            c.bars[0], c.bars[1], c.bars[2], c.bars[3], c.mapping
        );
        for secondary in [false, true] {
            if let Some(channel) =
                crate::pci::ide_channel(c.interface, c.command, c.bars, secondary)
            {
                for drive in 0..2 {
                    let disk = AtaDisk::at(channel, drive);
                    disk.init();
                    disk.report();
                }
            } else {
                println!(
                    "  {} channel: I/O disabled or invalid native BARs",
                    if secondary { "secondary" } else { "primary" }
                );
            }
        }
    });
    if ide == 0 {
        println!("No PCI IDE controller found; BIOS mode/PCI details above are needed.");
    }
    println!("Scan leaves the selected target unchanged. Use disk select to change it.");
}

/// Transfers stay on the mounted volume and never replace an existing name.
pub fn transfer(source:&str,destination:&str,operation:u32)->Result<()> {
    if operation>2 {return Err(Error::InvalidName);}
    let base=directory();let from=resolve_path(source,&base)?;let to=resolve_path(destination,&base)?;
    let mut src=[0;crate::fs_path::MAX_PATH];let n=from.encode(&mut src);let source=core::str::from_utf8(&src[..n]).unwrap();
    let mut dst=[0;crate::fs_path::MAX_PATH];let n=to.encode(&mut dst);let destination=core::str::from_utf8(&dst[..n]).unwrap();
    if volumes::reserved(destination) { return Err(Error::ReadOnly); }
    if volumes::reserved(source) {
        if operation != 1 { return Err(Error::ReadOnly); }
        let size = file_size(source)?;
        if size > crate::stream_protocol::MAX_FILE { return Err(Error::TooLarge); }
        let frames = crate::loader::Frames::new(size.max(1).div_ceil(4096)).ok_or(Error::OutOfMemory)?;
        let data = unsafe { core::slice::from_raw_parts_mut(frames.base() as *mut u8, size) };
        crate::debug::write_str("Storage: reading copy source from secondary volume\n");
        if read_image(source, data)? != size { return Err(Error::Io); }
        // Honour the existing copy contract: never replace a destination.
        create(destination)?;
        let result = save_image(destination, data);
        if result.is_err() { let _ = delete(destination); }
        return result;
    }
    let Some(fs)=(unsafe {(&*core::ptr::addr_of!(MOUNTED)).as_ref()}) else{return Err(Error::InvalidVolume);};
    if operation!=1 {
        match fs.is_directory(source) {
            Ok(()) if from.contains(&base)||crate::multitask::directory_in_use(&from)||crate::pty::directory_in_use(&from)=>return Err(Error::DirectoryBusy),
            Err(e) if e!=Error::NotDirectory=>return finish(Err(e)),_=>(),
        }
    }
    let result=if operation==0 {fs.rename(source,destination)}else {
        let frames=crate::loader::Frames::new(16).ok_or(Error::OutOfMemory)?;
        let data=unsafe {core::slice::from_raw_parts_mut(frames.base() as *mut u8,65536)};
        fs.transfer_tree(source,destination,operation==2,data)
    };
    finish(result)
}
pub fn directory_exists(name:&str)->Result<()> {
    let mut bytes=[0;crate::fs_path::MAX_PATH];let n=absolute(name,&mut bytes)?;
    if let Some(result) = volumes::directory(core::str::from_utf8(&bytes[..n]).unwrap()) { return result; }
    let result=match unsafe{&*core::ptr::addr_of!(MOUNTED)} {Some(fs)=>fs.is_directory(core::str::from_utf8(&bytes[..n]).unwrap()),None=>Err(Error::InvalidVolume)};finish(result)
}
pub fn save_image(name:&str,data:&[u8])->Result<()> {
    let mut bytes=[0;crate::fs_path::MAX_PATH];let n=absolute(name,&mut bytes)?;
    if volumes::reserved(core::str::from_utf8(&bytes[..n]).unwrap()) { return Err(Error::ReadOnly); }
    let result=match unsafe{&*core::ptr::addr_of!(MOUNTED)} {Some(fs)=>fs.save_image(core::str::from_utf8(&bytes[..n]).unwrap(),data),None=>Err(Error::InvalidVolume)};finish(result)
}

/// Exact cwd paths take precedence; bare names then search /APPS, .BIN before .ELF.
pub fn read_executable(name:&str,output:&mut[u8])->Result<usize> {let mut resolved=[0;105];read_executable_resolved(name,output,&mut resolved).map(|(size,_)|size)}
pub fn read_executable_resolved(name:&str,output:&mut[u8],resolved:&mut[u8;105])->Result<(usize,usize)> {
    fn candidate(path:&str,output:&mut[u8],resolved:&mut[u8;105])->Result<(usize,usize)> {
        let n = absolute(path, resolved)?;
        if volumes::reserved(core::str::from_utf8(&resolved[..n]).unwrap()) { return Err(Error::ReadOnly); }
        match read_image(path,output) {
            Ok(size)=>{let n=absolute(path,resolved)?;Ok((size,n))},
            Err(Error::NotFound) if path.len()>6 && path[..6].eq_ignore_ascii_case("/APPS/") && !path[6..].contains('/')=>{
                let leaf=&path[6..];let stem=leaf.split('.').next().unwrap();
                if !crate::app_install::valid_id(stem.as_bytes()) {return Err(Error::NotFound);}
                let mut nested=[0;105];let n=6+stem.len()+1+leaf.len();
                nested[..6].copy_from_slice(b"/APPS/");nested[6..6+stem.len()].copy_from_slice(stem.as_bytes());nested[6+stem.len()]=b'/';nested[7+stem.len()..n].copy_from_slice(leaf.as_bytes());
                let nested=core::str::from_utf8(&nested[..n]).unwrap();let size=read_image(nested,output)?;
                let n=absolute(nested,resolved)?;Ok((size,n))
            },
            Err(e)=>Err(e),
        }
    }
    let result=candidate(name,output,resolved);
    if !matches!(result,Err(Error::NotFound))||name.contains('/')||name.contains('\\') {return result;}
    let mut path=[0u8;105];
    for ext in [".BIN",".ELF",""] {
        if name.contains('.')&&!ext.is_empty() {continue;}
        let n=6+name.len()+ext.len();if n>path.len() {return Err(Error::InvalidName);}
        path[..6].copy_from_slice(b"/APPS/");path[6..6+name.len()].copy_from_slice(name.as_bytes());path[6+name.len()..n].copy_from_slice(ext.as_bytes());
        let result=candidate(core::str::from_utf8(&path[..n]).unwrap(),output,resolved);
        if !matches!(result,Err(Error::NotFound)) {return result;}
    }
    Err(Error::NotFound)
}


pub fn file_size(name:&str)->Result<usize>{let mut bytes=[0;crate::fs_path::MAX_PATH];let n=absolute(name,&mut bytes)?;let name=core::str::from_utf8(&bytes[..n]).unwrap();if let Some(result) = volumes::read(name, |fs, path| fs.file_size(path)) { return result; }let result=match unsafe{&*core::ptr::addr_of!(MOUNTED)}{Some(fs)=>fs.file_size(name),None=>Err(Error::InvalidVolume)};finish(result)}
pub fn save_large(name:&str,data:&[u8])->Result<()>{let mut bytes=[0;crate::fs_path::MAX_PATH];let n=absolute(name,&mut bytes)?;let name=core::str::from_utf8(&bytes[..n]).unwrap();if volumes::reserved(name) {return Err(Error::ReadOnly);}let result=match unsafe{&*core::ptr::addr_of!(MOUNTED)}{Some(fs)=>fs.save_large(name,data),None=>Err(Error::InvalidVolume)};finish(result)}

// Physical-console-only audit: the desktop worker must have released every FS reference.
#[derive(Clone, Copy)]
struct RepairPreview {
    report: fat16::check::Report,
    epoch: u32,
    boot: bool,
    target: Option<crate::disk_target::Target>,
}
static mut REPAIR_PENDING: Option<RepairPreview> = None;
pub fn cancel_repair() { unsafe { REPAIR_PENDING = None; } }
fn print_check(r: fat16::check::Report) {
    println!("FAT16 sector {}: {} files, {} directories",r.volume_start,r.files,r.directories);
    println!("Clusters: {} live, {} free, {} orphan, {} bad, {} reserved",r.referenced,r.free,r.orphans,r.bad,r.reserved);
    println!("Errors: {} mirror entries ({} unsafe), {} headers",r.mirrors,r.unsafe_mirrors,r.headers);
    println!("Chains: {} broken, {} loops, {} crosslinks, {} size errors",r.broken,r.loops,r.cross_links,r.sizes);
    println!("Other: {} invalid links, {} directory errors, {} scan limits",r.invalid_links,r.directory_errors,r.limits);
    println!("fsck: {}",if r.clean() {"clean"} else if r.repairable() {"orphan cleanup available"} else {"damage found; automatic repair refused"});
}
pub fn check_command(argument: &str) {
    if crate::multitask::active() || crate::pty::current().is_some() {
        cancel_repair();
        println!("Close the desktop and run fsck from the physical console.");return;
    }
    let result = check_selected(argument);
    if let Err(error)=result {
        crate::bios_disk::invalidate_cache();
        if matches!(error,Error::Io|Error::Corrupt|Error::InvalidVolume) && is_mounted() {
            unsafe {MOUNTED=None;}
            reset_directory();
            println!("Volume detached after failed scan. File commands now use RAM.");
        }
        println!("fsck failed: {}",error.message());
    }
}
fn check_selected(argument: &str) -> Result<()> {
    use fat16::check::{scan,repair_orphans,WORKSPACE_WORDS};
    if matches!(unsafe { MOUNTED }, Some(Volume::Fat32(_))) {
        println!("fsck supports FAT16 only.");
        return Ok(());
    }
    // Confirmation is one-shot, including failure and target changes.
    let pending = unsafe { REPAIR_PENDING };
    cancel_repair();
    if !matches!(argument,""|"repair-orphans"|"confirm") {
        println!("Usage: fsck | fsck repair-orphans | fsck confirm");return Ok(());
    }
    if argument != "" && is_mounted() { return Err(Error::Mounted); }
    if argument == "confirm" && pending.is_none() { return Err(Error::RepairConfirmationRequired); }
    let device: &dyn BlockDevice = if boot_selected() {
        if !crate::bios_disk::BOOT.init() {return Err(Error::Io);}
        &crate::bios_disk::BOOT
    } else { init_disk()?; device() };
    let frames = crate::loader::Frames::new((WORKSPACE_WORDS*2+4095)/4096).ok_or(Error::OutOfMemory)?;
    let scratch=unsafe {core::slice::from_raw_parts_mut(frames.base() as *mut u16,WORKSPACE_WORDS)};
    crate::bios_disk::invalidate_cache();
    report_target();
    if argument == "confirm" {
        let preview=pending.unwrap();
        if preview.epoch!=volume_epoch() || preview.boot!=boot_selected() || preview.target!=unsafe{SELECTED} {
            return Err(Error::DiskChanged);
        }
        let after=repair_orphans(device,scratch,preview.report)?;
        crate::bios_disk::invalidate_cache();
        reset_directory();
        print_check(after);
        println!("Reclaimed {} orphan clusters. Run mount to use this drive.",preview.report.orphans);
        return Ok(());
    }
    let report=scan(device,scratch)?;
    print_check(report);
    if argument == "" {
        println!("Read-only scan; no changes made.");
        if !report.clean() && is_mounted() {
            // Detach without writing or flushing damaged metadata.
            unsafe {MOUNTED=None;}
            reset_directory();
            println!("Damaged volume detached. File commands now use RAM.");
        }
    } else if !report.repairable() {
        return Err(Error::Corrupt);
    } else if report.orphans == 0 {
        println!("No orphan clusters to reclaim.");
    } else {
        println!("Preview: free {} clusters ({} bytes) on the target above.",report.orphans,report.orphans as u64*report.cluster_bytes as u64);
        println!("This discards lost/unfinished file data in those clusters.");
        println!("To apply, enter: fsck confirm");
        println!("Any other command cancels confirmation.");
        unsafe {REPAIR_PENDING=Some(RepairPreview{report,epoch:volume_epoch(),boot:boot_selected(),target:SELECTED});}
    }
    Ok(())
}

/// Positional file operations share normal path resolution, error detachment and volume checks.
pub fn read_at(path:&str,offset:u32,output:&mut[u8])->Result<usize> {
    let mut name=[0;crate::fs_path::MAX_PATH];let n=absolute(path,&mut name)?;
    let path=core::str::from_utf8(&name[..n]).unwrap();
    if let Some(result) = volumes::read(path, |fs, path| fs.read_at(path, offset, output)) { return result; }
    let result=match unsafe {&*core::ptr::addr_of!(MOUNTED)} {Some(fs)=>fs.read_at(path,offset,output),None=>Err(Error::InvalidVolume)};
    finish(result)
}
pub fn write_at(path:&str,offset:u32,input:&[u8])->Result<()> {
    let mut name=[0;crate::fs_path::MAX_PATH];let n=absolute(path,&mut name)?;
    let path=core::str::from_utf8(&name[..n]).unwrap();
    if volumes::reserved(path) { return Err(Error::ReadOnly); }
    let result=match unsafe {&*core::ptr::addr_of!(MOUNTED)} {Some(fs)=>fs.write_at(path,offset,input),None=>Err(Error::InvalidVolume)};
    finish(result)
}
pub fn resize_file(path:&str,length:u32)->Result<()> {
    let mut name=[0;crate::fs_path::MAX_PATH];let n=absolute(path,&mut name)?;
    let path=core::str::from_utf8(&name[..n]).unwrap();
    if volumes::reserved(path) { return Err(Error::ReadOnly); }
    let result=match unsafe {&*core::ptr::addr_of!(MOUNTED)} {Some(fs)=>fs.resize_file(path,length),None=>Err(Error::InvalidVolume)};
    finish(result)
}

/// Kernel-only whole-image reader. The userspace whole-file ABI is unchanged.
pub fn read_image(name:&str,output:&mut[u8])->Result<usize> {
    let mut path=[0;crate::fs_path::MAX_PATH];let n=absolute(name,&mut path)?;
    let path=core::str::from_utf8(&path[..n]).unwrap();
    if let Some(result) = volumes::read(path, |fs, path| fs.read_image(path, output)) { return result; }
    let result=match unsafe {&*core::ptr::addr_of!(MOUNTED)} {
        Some(fs)=>fs.read_image(path,output),
        None=>match output.get_mut(..MAX_FILE_SIZE) {
            Some(bytes)=>vfs::read(path,bytes.try_into().unwrap()),None=>Err(Error::TooLarge),
        },
    };finish(result)
}
