//! Common x64 firmware services used before either kernel takes control.
use core::{ptr,slice};
use crate::display_layout;
const GOP: [u32; 4] = [0x9042a9de, 0x4a3823dc, 0xde7afb96, 0x6a5180d0];
pub fn trace(byte: u8) {
    unsafe { core::arch::asm!("out dx, al", in("dx") 0xe9u16, in("al") byte, options(nomem, nostack)); }
}

pub unsafe fn at(base: usize, offset: usize) -> usize {
    ptr::read_unaligned((base + offset) as *const usize)
}

pub fn word(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

pub unsafe fn framebuffer(bs: usize, requested: Option<(u16,u16)>) -> Option<([u32; 5],u32)> {
    let locate: extern "efiapi" fn(*const u32, usize, &mut usize) -> usize =
        core::mem::transmute(at(bs, 320));
    let mut gop = 0;
    if locate(GOP.as_ptr(), 0, &mut gop) != 0 { return None; }
    trace(b'L');
    let query: extern "efiapi" fn(usize, u32, &mut usize, &mut usize) -> usize =
        core::mem::transmute(at(gop, 0));
    let set: extern "efiapi" fn(usize, u32) -> usize = core::mem::transmute(at(gop, 8));
    let free: extern "efiapi" fn(usize) -> usize = core::mem::transmute(at(bs, 72));
    let mode = at(gop, 24);
    let modes = ptr::read_unaligned(mode as *const u32);
    // Use the panel target first, then common modes already supported by
    // Xinyi's compositor. The recovery build requests only 800x600.
    let preference = [4, 2, 1, 3, 0];
    let mut supported=0;
    let mut candidates = [None; 5];
    for index in 0..modes {
        let (mut size, mut info) = (0, 0);
        if query(gop, index, &mut size, &mut info) != 0 { continue; }
        if size >= 36 && info != 0 {
            let data = slice::from_raw_parts(info as *const u8, 36);
            let (width, height, format, pitch) = (word(data, 4), word(data, 8), word(data, 12), word(data, 32));
            if format <= 1 && (width..=4096).contains(&pitch) {
                if let Some(rank) = display_layout::MODES.iter().position(|&(w,h)| (u32::from(w),u32::from(h)) == (width,height)) {
                    // Prefer the firmware's BGR layout for direct framebuffer copies.
                    if candidates[rank].is_none_or(|(_, _, _, _, old)| old == 0) {
                        candidates[rank] = Some((index, width, height, pitch * 4, format));
                    }
                    supported|=1<<rank;
                }
            }
        }
        if info != 0 { free(info); }
    }
    let requested=requested.and_then(|mode|display_layout::MODES.iter().position(|&pair|pair==mode));
    let order=if cfg!(safe_video) { [Some(0),None,None,None,None,None] }
        else { [requested,Some(preference[0]),Some(preference[1]),Some(preference[2]),Some(preference[3]),Some(preference[4])] };
    for (index, width, height, pitch, format) in order.into_iter().flatten().filter_map(|i|candidates[i]) {
        if set(gop, index) != 0 { continue; }
        let mode = at(gop, 24);
        let base = at(mode, 24);
        let bytes = pitch as usize * height as usize;
        if base != 0 && base % 4 == 0 && base.checked_add(bytes).is_some_and(|end| end <= u32::MAX as usize)
            && at(mode, 32) >= bytes
        {
            return Some(([base as u32, width, height, pitch, format],if cfg!(safe_video) {1} else {supported}));
        }
    }
    None
}
