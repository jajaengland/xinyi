#![no_std]
#![no_main]

use core::{ptr, slice};
mod firmware;
use firmware::{at,framebuffer,trace,word};

#[allow(dead_code)]
#[path = "../../src/display_layout.rs"]
mod display_layout;

const ERROR: usize = 1 << 63;
const KERNEL: &[u8] = include_bytes!(env!("XINYI_EFI_KERNEL"));
#[used]
static DATA_PARTITION: [u8; 32] = *include_bytes!(env!("XINYI_EFI_TARGET"));
const DISK: &[u8] = include_bytes!(env!("XINYI_EFI_DISK"));
const TRANSITION: &[u8] = include_bytes!(env!("XINYI_EFI_TRANSITION"));
const PCI_IO: [u32; 4] = [0x4cf5b200, 0x4ca568b8, 0x3eb2ec9e, 0x9a02503f];
const BLOCK_IO: [u32; 4] = [0x964e5b21, 0x11d26459, 0xa000398e, 0x3b7269c9];
const SIMPLE_FS: [u32; 4] = [0x964e5b22, 0x11d26459, 0xa000398e, 0x3b7269c9];
const DEVICE_PATH: [u32; 4] = [0x09576e91, 0x11d26d3f, 0xa000398e, 0x3b7269c9];
type LocateHandles = extern "efiapi" fn(u32, *const u32, usize, &mut usize, &mut *const usize) -> usize;
type HandleProtocol = extern "efiapi" fn(usize, *const u32, &mut usize) -> usize;
type ConnectController = extern "efiapi" fn(usize, usize, usize, u8) -> usize;
type FreePool = extern "efiapi" fn(*const usize) -> usize;

unsafe fn put(addr: u64, offset: usize, value: u32) {
    ptr::write_unaligned((addr as usize + offset) as *mut u32, value);
}

unsafe fn allocate(bs: usize, address: &mut u64, pages: usize, policy: u32) -> bool {
    let call: extern "efiapi" fn(u32, u32, usize, &mut u64) -> usize =
        core::mem::transmute(at(bs, 40));
    call(policy, 1, pages, address) == 0
}

unsafe fn connect_sata(bs: usize) {
    let locate: LocateHandles = core::mem::transmute(at(bs, 312));
    let protocol: HandleProtocol = core::mem::transmute(at(bs, 152));
    let connect: ConnectController = core::mem::transmute(at(bs, 264));
    let free: FreePool = core::mem::transmute(at(bs, 72));
    let (mut count, mut handles) = (0, ptr::null());
    // Fast boot may leave internal SATA untouched when the firmware boots USB.
    if locate(2, PCI_IO.as_ptr(), 0, &mut count, &mut handles) != 0 || handles.is_null() { return; }
    for &handle in slice::from_raw_parts(handles, count) {
        let mut pci = 0;
        if protocol(handle, PCI_IO.as_ptr(), &mut pci) != 0 || pci == 0 { continue; }
        let read: extern "efiapi" fn(usize, u32, u32, usize, &mut u32) -> usize =
            core::mem::transmute(at(pci, 48));
        let mut class = 0;
        if read(pci, 2, 8, 1, &mut class) == 0 && class >> 8 == 0x010601 {
            if connect(handle, 0, 0, 1) == 0 { trace(b'S'); }
        }
    }
    free(handles);
}

unsafe fn is_data_partition(mut path: *const u8, id: &[u8; 16]) -> bool {
    for _ in 0..64 {
        let header = slice::from_raw_parts(path, 4);
        let len = u16::from_le_bytes([header[2],header[3]]) as usize;
        if len < 4 || header[0] == 0x7f { break; }
        if header[0..2] == [4,1] && len == 42 {
            let node = slice::from_raw_parts(path, len);
            return node[40..42] == [2,2] && node[24..40] == *id;
        }
        path = path.add(len);
    }
    false
}

unsafe fn preferred_mode(bs: usize, id: &[u8; 16]) -> Option<(u16,u16)> {
    if *id == [0; 16] || !DISK.is_empty() { return None; }
    let locate: LocateHandles = core::mem::transmute(at(bs,312));
    let protocol: HandleProtocol = core::mem::transmute(at(bs,152));
    let connect: ConnectController = core::mem::transmute(at(bs,264));
    let free: FreePool = core::mem::transmute(at(bs,72));
    let (mut count,mut handles)=(0,ptr::null());
    if locate(2,BLOCK_IO.as_ptr(),0,&mut count,&mut handles)!=0 || handles.is_null() { return None; }
    let mut target=None;
    for &handle in slice::from_raw_parts(handles,count) {
        let mut path=0;
        if protocol(handle,DEVICE_PATH.as_ptr(),&mut path)==0 && path!=0 && is_data_partition(path as *const u8,id) {
            if target.replace(handle).is_some() { target=None; break; }
        }
    }
    free(handles);
    let handle=target?;
    let mut fs=0;
    if protocol(handle,SIMPLE_FS.as_ptr(),&mut fs)!=0 {
        connect(handle,0,0,0);
        if protocol(handle,SIMPLE_FS.as_ptr(),&mut fs)!=0 { return None; }
    }
    if fs==0 { return None; }
    let open_volume: extern "efiapi" fn(usize, &mut usize) -> usize = core::mem::transmute(at(fs,8));
    let mut root=0;
    if open_volume(fs,&mut root)!=0 || root==0 { return None; }
    let open: extern "efiapi" fn(usize, &mut usize, *const u16, u64, u64) -> usize = core::mem::transmute(at(root,8));
    let close_root: extern "efiapi" fn(usize) -> usize = core::mem::transmute(at(root,16));
    let name=[92,68,73,83,80,76,65,89,46,67,70,71,0]; // \\DISPLAY.CFG
    let mut file=0;
    let status=open(root,&mut file,name.as_ptr(),1,0);
    let mut bytes=[0u8;10];
    let mut length=bytes.len();
    let result=if status==0 && file!=0 {
        let read: extern "efiapi" fn(usize, &mut usize, *mut u8) -> usize = core::mem::transmute(at(file,32));
        let close: extern "efiapi" fn(usize) -> usize = core::mem::transmute(at(file,16));
        let status=read(file,&mut length,bytes.as_mut_ptr());
        close(file);
        (status==0).then(|| bytes.get(..length)).flatten().and_then(|data| {
            display_layout::decode_preferences(data).map(|(w,h,_)|(w,h)).or_else(|| display_layout::decode(data))
        })
    } else { None };
    close_root(root);
    result
}

#[no_mangle]
unsafe extern "efiapi" fn efi_main(image: usize, system: usize) -> usize {
    trace(b'E');
    let bs = at(system, 96);
    if cfg!(connect_sata) { connect_sata(bs); }
    let config = at(system, 112);
    let mut rsdp = None;
    for i in 0..at(system, 104) {
        let entry = config + 24*i;
        let guid = slice::from_raw_parts(entry as *const u8, 16);
        if guid == [0x71,0xe8,0x68,0x88,0xf1,0xe4,0xd3,0x11,0xbc,0x22,0,0x80,0xc7,0x3c,0x88,0x81] {
            let address = at(entry, 16);
            if address != 0 { rsdp = Some(address); break; }
        }
    }
    let id=core::array::from_fn(|i|ptr::read_volatile(DATA_PARTITION.as_ptr().add(16+i)));
    let requested=if cfg!(safe_video) {None} else {preferred_mode(bs,&id)};
    let Some((video,modes)) = framebuffer(bs,requested) else { return ERROR | 3; };
    trace(b'G');
    let entry = word(KERNEL, 0);
    let memory = word(KERNEL, 4) as usize;
    let payload = &KERNEL[8..];
    let mut kernel = 0x100000;
    if !allocate(bs, &mut kernel, memory.div_ceil(4096), 2) { return ERROR | 9; }
    ptr::write_bytes(kernel as *mut u8, 0, memory);
    ptr::copy_nonoverlapping(payload.as_ptr(), kernel as *mut u8, payload.len());
    let mut disk = 0;
    let mut work = 0x3fffffff;
    if !allocate(bs, &mut work, 65, 1) {
        return ERROR | 9;
    }
    if !DISK.is_empty() {
        disk = 0x3fffffff;
        if !allocate(bs, &mut disk, DISK.len().div_ceil(4096), 1) { return ERROR | 9; }
        ptr::copy_nonoverlapping(DISK.as_ptr(), disk as *mut u8, DISK.len());
    }
    ptr::write_bytes(work as *mut u8, 0, 4096);
    let jump = work + 4096;
    ptr::copy_nonoverlapping(TRANSITION.as_ptr(), jump as *mut u8, TRANSITION.len());
    let map_buffer = work + 8192;
    let mmap = work + 56 * 4096;
    put(work, 0, (1 << 6) | (1 << 31));
    put(work, 48, mmap as u32);
    if let Some(address) = rsdp {
        ptr::copy_nonoverlapping(address as *const u8, (work + 128) as *mut u8, 36);
    }
    ptr::copy_nonoverlapping(id.as_ptr(),(work+168) as *mut u8,id.len());
    put(work,184,0x58444d00|modes);
    put(work, 64, 0x31494645);
    put(work, 68, disk as u32);
    put(work, 72, DISK.len() as u32);
    for (index, value) in video.into_iter().enumerate() { put(work, 76 + index * 4, value); }
    trace(b'M');
    let get_map: extern "efiapi" fn(&mut usize, u64, &mut usize, &mut usize, &mut u32) -> usize =
        core::mem::transmute(at(bs, 56));
    let exit: extern "efiapi" fn(usize, usize) -> usize = core::mem::transmute(at(bs, 232));
    for _ in 0..3 {
        let (mut size, mut key, mut stride, mut version) = (54 * 4096, 0, 0, 0);
        if get_map(&mut size, map_buffer, &mut key, &mut stride, &mut version) != 0 || stride < 40 {
            break;
        }
        let mut length = 0;
        for desc in slice::from_raw_parts(map_buffer as *const u8, size).chunks_exact(stride) {
            // Keep loader, runtime, ACPI NVS and MMIO ranges reserved.
            let kind = match word(desc, 0) {
                7 => 1,
                9 => 3,
                10 => 4,
                _ => continue,
            };
            if length + 24 > 9 * 4096 { return ERROR | 9; }
            put(mmap, length, 20);
            put(mmap, length + 4, word(desc, 8));
            put(mmap, length + 8, word(desc, 12));
            let bytes = u64::from_le_bytes(desc[24..32].try_into().unwrap()).saturating_mul(4096);
            put(mmap, length + 12, bytes as u32);
            put(mmap, length + 16, (bytes >> 32) as u32);
            put(mmap, length + 20, kind);
            length += 24;
        }
        put(work, 44, length as u32);
        if exit(image, key) == 0 {
            trace(b'J');
            let enter: extern "efiapi" fn(u32, u32) -> ! = core::mem::transmute(jump as usize);
            enter(entry, work as u32);
        }
    }
    ERROR | 2
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop { core::hint::spin_loop(); }
}
