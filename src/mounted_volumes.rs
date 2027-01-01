use super::*;

const ROOT: &str = "/VOLUMES";
const ROOT_NAME: &[u8; 11] = b"VOLUMES    ";
const LIMIT: usize = 16;
const INTERNAL_LIMIT: usize = 25 - USB_LIMIT;
#[derive(Clone, Copy)]
struct AdditionalVolume {
    disk: usize,
    ordinal: usize,
    volume: Volume<'static>,
}

enum Backend { Ide(AtaDisk), Sata(crate::ahci_check::Disk) }
impl Backend {
    fn device(&self) -> &dyn BlockDevice {
        match self { Self::Ide(disk) => disk, Self::Sata(disk) => disk }
    }
}
static mut DEVICES: [Option<Backend>; LIMIT] = [const { None }; LIMIT];
static mut VOLUMES: [Option<Volume<'static>>; LIMIT] = [None; LIMIT];
static mut ADDITIONAL: [Option<AdditionalVolume>; INTERNAL_LIMIT] = [None; INTERNAL_LIMIT];
static mut READY: bool = false;
static mut EXPOSED: bool = false;
use crate::directory_protocol::USB_VOLUME_LIMIT as USB_LIMIT;
#[derive(Clone, Copy)]
struct UsbVolume { owner: usize, volume: Volume<'static> }
static mut USB_VOLUMES: [Option<UsbVolume>; USB_LIMIT] = [None; USB_LIMIT];

pub(super) fn reset() {
    // Drop all views before replacing their backing devices.
    unsafe {
        VOLUMES = [None; LIMIT];
        ADDITIONAL = [None; INTERNAL_LIMIT];
        DEVICES = [const { None }; LIMIT];
        READY = false;
        EXPOSED = false;
        USB_VOLUMES = [None; USB_LIMIT];
    }
}

fn prepare() {
    if unsafe { READY } { return; }
    unsafe { READY = true; }
    let primary = unsafe { MOUNTED };
    let Some(primary) = primary else { return; };
    // An existing on-disk file or directory keeps its name and takes priority.
    if !matches!(primary.is_directory(ROOT), Err(Error::NotFound)) { return; }
    let mut extra = 0;
    // The live volume is a RAM copy; enumerate siblings only on a real mounted disk.
    if !live_boot() && primary.start_sector() != 0 {
        let system_device = if boot_selected() { &crate::bios_disk::BOOT as &dyn BlockDevice } else { device() };
        add_siblings(system_device, primary, 0, &mut extra);
    }
    discover();
    let drives = unsafe { DRIVES };
    let mut primary_count = 0;
    for (index, drive) in drives.into_iter().enumerate() {
        let Some(drive) = drive.filter(|d| d.fat.is_some()) else { continue; };
        if !boot_selected() && !live_boot() && !sata_selected() && target().ok() == Some(drive.target) { continue; }
        let backend = match drive.interface {
            Interface::Ide(channel) => {
                let disk = AtaDisk::at(channel, drive.target.drive());
                if !disk.init() { continue; }
                Backend::Ide(disk)
            }
            Interface::Sata(controller, port) => {
                let Some(disk) = crate::ahci_check::Disk::probe(controller, port) else { continue; };
                if unsafe { SATA_DISK }.is_some_and(|system| system.same_port(&disk)) && !boot_selected() { continue; }
                Backend::Sata(disk)
            }
        };
        if boot_selected() && refuse_boot_alias(backend.device()).is_err() { continue; }
        unsafe {
            let slot = core::ptr::addr_of_mut!(DEVICES).cast::<Option<Backend>>().add(index);
            slot.write(Some(backend));
            let disk = (&*slot).as_ref().unwrap();
            let device = disk.device();
            let Ok(first) = Volume::new(device) else { continue; };
            (*core::ptr::addr_of_mut!(VOLUMES))[index] = Some(first);
            primary_count += 1;
            add_siblings(device, first, index + 1, &mut extra);
        }
    }
    unsafe {
        (&mut *core::ptr::addr_of_mut!(ADDITIONAL))[INTERNAL_LIMIT - primary_count..].fill(None);
        EXPOSED = primary_count != 0 || extra != 0;
    }
}

fn add_siblings(device: &'static dyn BlockDevice, primary: Volume<'_>, disk: usize, count: &mut usize) {
    if primary.start_sector() == 0 || *count == INTERNAL_LIMIT { return; }
    let Ok(partitions) = partition_volumes(device) else { return; };
    let mut ordinal = 2;
    for volume in partitions.into_iter().flatten() {
        if volume.start_sector() == primary.start_sector() { continue; }
        if *count == INTERNAL_LIMIT { break; }
        unsafe {
            (*core::ptr::addr_of_mut!(ADDITIONAL))[*count] = Some(AdditionalVolume { disk, ordinal, volume });
        }
        *count += 1;
        ordinal += 1;
    }
}

pub(super) fn root_visible() -> bool {
    prepare();
    unsafe { EXPOSED || usb_volume(0).is_some() }
}

fn partition_volumes(device: &'static dyn BlockDevice) -> Result<[Option<Volume<'static>>; USB_LIMIT]> {
    use crate::fat32::{self, gpt, Fat32};
    let mut volumes = [None; USB_LIMIT];
    let mut count = 0;
    let mut add = |result| match result {
        Ok(volume) => { volumes[count] = Some(volume); count += 1; Ok(count == USB_LIMIT) }
        Err(Error::InvalidVolume) => Ok(false),
        Err(error) => Err(error),
    };
    let boot = fat32::sector(device, 0)?;
    if fat16::protective_mbr(&boot) {
        for part in gpt::table(device)?.into_iter().flatten().filter(|part| part.kind == gpt::Kind::Data) {
            let header = fat32::sector(device, part.start)?;
            let size = part.end - part.start + 1;
            let volume = Fat32::at(device, part.start, size, &header).map(|mut fs| {
                fs.gpt = true;
                Volume::Fat32(fs)
            });
            if add(volume)? { break; }
        }
    } else {
        let size = device.block_count();
        let whole = match Fat16::at(device, 0, size, &boot, true) {
            Ok(fs) => Ok(Volume::Fat16(fs)),
            Err(Error::InvalidVolume) => Fat32::at(device, 0, size, &boot).map(Volume::Fat32),
            Err(error) => Err(error),
        };
        if !matches!(whole, Err(Error::InvalidVolume)) {
            add(whole)?;
            return Ok(volumes);
        }
        if boot[510..] != [0x55, 0xaa] { return Err(Error::InvalidVolume); }
        let entries = boot[446..510].chunks_exact(16);
        let mut ranges = [(0u32, 0u32); 4];
        for (index, entry) in entries.clone().enumerate() {
            if entry[4] == 0 { continue; }
            let start = u32::from_le_bytes(entry[8..12].try_into().unwrap());
            let length = u32::from_le_bytes(entry[12..16].try_into().unwrap());
            let end = start.checked_add(length).ok_or(Error::Corrupt)?;
            if start == 0 || length == 0 || end > size
                || ranges[..index].iter().any(|&(a, b)| start < b && a < end)
            {
                return Err(Error::Corrupt);
            }
            ranges[index] = (start, end);
        }
        for (entry, (start, end)) in entries.zip(ranges) {
            let volume = match entry[4] {
                0x04 | 0x06 | 0x0e => Fat16::at(device, start, end - start, &fat32::sector(device, start)?, true).map(Volume::Fat16),
                0x0b | 0x0c => Fat32::at(device, start, end - start, &fat32::sector(device, start)?).map(Volume::Fat32),
                _ => continue,
            };
            if add(volume)? { break; }
        }
    }
    if count == 0 { Err(Error::InvalidVolume) } else { Ok(volumes) }
}

pub(crate) fn attach_usb(owner: usize) -> Result<()> {
    let primary = unsafe { MOUNTED }.ok_or(Error::InvalidVolume)?;
    if !matches!(primary.is_directory(ROOT), Err(Error::NotFound)) { return Err(Error::Exists); }
    let volumes = partition_volumes(&crate::xhci::USB_DISKS[owner])?;
    let slots = unsafe { &mut *core::ptr::addr_of_mut!(USB_VOLUMES) };
    let free = slots.iter().filter(|slot| slot.is_none_or(|entry| entry.owner == owner)).count();
    if volumes.iter().flatten().count() > free { return Err(Error::Full); }
    for slot in slots.iter_mut() {
        if slot.is_some_and(|entry| entry.owner == owner) { *slot = None; }
    }
    let mut empty = slots.iter_mut().filter(|slot| slot.is_none());
    for volume in volumes.into_iter().flatten() {
        *empty.next().unwrap() = Some(UsbVolume { owner, volume });
    }
    Ok(())
}

pub(crate) fn detach_usb(owner: Option<usize>) -> u32 {
    let mut removed = 0;
    for (index, slot) in unsafe { &mut *core::ptr::addr_of_mut!(USB_VOLUMES) }.iter_mut().enumerate() {
        if slot.is_some_and(|entry| owner.is_none_or(|owner| entry.owner == owner)) {
            *slot = None;
            removed |= 1 << index;
        }
    }
    removed
}

pub(crate) fn usb_mounted() -> bool {
    unsafe { (&*core::ptr::addr_of!(USB_VOLUMES)).iter().any(Option::is_some) }
}

pub(super) fn usb_owner(name: &[u8; 11]) -> Option<usize> {
    let length = name.iter().position(|&byte| byte == b' ').unwrap_or(name.len());
    let index = crate::directory_protocol::usb_volume_index(&name[..length])?;
    unsafe { USB_VOLUMES[index] }.map(|entry| entry.owner)
}

fn usb_volume(index: usize) -> Option<Volume<'static>> {
    let entry = unsafe { USB_VOLUMES[index] }?;
    crate::xhci::USB_DISKS[entry.owner].present().then_some(entry.volume)
}

fn is_namespace(path: &str) -> bool {
    path == ROOT || path.starts_with("/VOLUMES/")
}

pub(super) fn reserved(path: &str) -> bool {
    is_namespace(path) && (root_visible() || usb_mounted())
}

enum Route<'a> { Root, Disk(Volume<'static>, &'a str) }

fn additional_name(disk: usize, ordinal: usize) -> [u8; 11] {
    [
        b'D', b'0' + (disk / 10) as u8, b'0' + (disk % 10) as u8,
        b'P', b'0' + (ordinal / 10) as u8, b'0' + (ordinal % 10) as u8,
        b' ', b' ', b' ', b' ', b' ',
    ]
}
impl AdditionalVolume {
    fn name(&self) -> [u8; 11] {
        if self.disk == 0 {
            let mut name = *b"SYSP00     ";
            name[4] += (self.ordinal / 10) as u8;
            name[5] += (self.ordinal % 10) as u8;
            name
        } else {
            additional_name(self.disk, self.ordinal)
        }
    }
}

fn route(path: &str) -> Option<Result<Route<'_>>> {
    if !reserved(path) { return None; }
    if path == ROOT { return Some(Ok(Route::Root)); }
    let rest = &path[ROOT.len()+1..];
    let (drive, subpath) = rest.split_once('/').map_or((rest, "/"), |(id, _)| (id, &rest[id.len()..]));
    if let Some(index) = crate::directory_protocol::usb_volume_index(drive.as_bytes()) {
        return Some(usb_volume(index).map(|volume| Route::Disk(volume, subpath)).ok_or(Error::NotFound));
    }
    if let Some(extra) = unsafe { &*core::ptr::addr_of!(ADDITIONAL) }.iter().flatten()
        .find(|extra| extra.name()[..6] == *drive.as_bytes())
    {
        return Some(Ok(Route::Disk(extra.volume, subpath)));
    }
    let index = drive.strip_prefix("DRIVE").and_then(|id| id.parse::<usize>().ok())
        .and_then(|n| n.checked_sub(1)).filter(|n| *n < LIMIT);
    let volume = index.and_then(|index| unsafe { VOLUMES[index] });
    Some(volume.map(|volume| Route::Disk(volume, subpath)).ok_or(Error::NotFound))
}

pub(super) fn read<T>(path: &str, read: impl FnOnce(Volume<'_>, &str) -> Result<T>) -> Option<Result<T>> {
    route(path).map(|route| match route? {
        Route::Disk(fs, subpath) => {
            let result = read(fs, subpath);
            let disconnected = path.strip_prefix("/VOLUMES/").and_then(|rest| rest.split('/').next())
                .and_then(|name| crate::directory_protocol::usb_volume_index(name.as_bytes()))
                .and_then(|index| unsafe { USB_VOLUMES[index] })
                .is_some_and(|entry| !crate::xhci::USB_DISKS[entry.owner].link_ready());
            if result.is_err() && disconnected
            {
                return Err(Error::Disconnected);
            }
            result
        }
        Route::Root => Err(Error::NotFile),
    })
}

pub(super) fn directory(path: &str) -> Option<Result<()>> {
    route(path).map(|route| match route? {
        Route::Root => Ok(()),
        Route::Disk(fs, subpath) => fs.is_directory(subpath),
    })
}

pub(super) fn list(path: &str, visit: &mut impl FnMut(&[u8; 11], usize, bool)) -> Option<Result<()>> {
    route(path).map(|route| match route? {
        Route::Root => {
            let additional = unsafe { &*core::ptr::addr_of!(ADDITIONAL) };
            for extra in additional.iter().flatten().filter(|part| part.disk == 0) {
                visit(&extra.name(), 0, true);
            }
            for (slot, volume) in unsafe { &*core::ptr::addr_of!(VOLUMES) }.iter().enumerate() {
                if volume.is_none() { continue; }
                let mut name = *b"DRIVE      ";
                let number = slot + 1;
                if number >= 10 {
                    name[5] = b'0' + (number / 10) as u8;
                    name[6] = b'0' + (number % 10) as u8;
                } else { name[5] = b'0' + number as u8; }
                visit(&name, 0, true);
                for extra in additional.iter().flatten().filter(|part| part.disk == slot + 1) {
                    visit(&extra.name(), 0, true);
                }
            }
            for index in 0..USB_LIMIT {
                if usb_volume(index).is_none() { continue; }
                let mut name = *b"USB        ";
                if index != 0 { name[3] = b'1' + index as u8; }
                visit(&name, 0, true);
            }
            Ok(())
        }
        Route::Disk(fs, subpath) => fs.list_entries(subpath, visit),
    })
}

pub(super) fn add_root(path: &str, visit: impl FnOnce(&[u8; 11], usize, bool)) {
    if path == "/" && root_visible() { visit(ROOT_NAME, 0, true); }
}
