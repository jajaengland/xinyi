use crate::display_layout::{self as layout, MODES};
use core::sync::atomic::{AtomicU32, Ordering};

const PATH: &str = "/DISPLAY.CFG";
static PREFERENCES: AtomicU32 = AtomicU32::new(0);

pub(crate) fn firmware_mode() -> Option<(u16, u16)> {
    let [_, _, _, width, height, ..] = crate::multiboot::efi_handoff()?;
    Some((width as u16, height as u16))
}

fn preferences() -> ((u16,u16), u16) {
    let value = PREFERENCES.load(Ordering::Relaxed);
    if value == 0 { return (firmware_mode().unwrap_or((800,600)),100); }
    (MODES[(value & 255) as usize], (value >> 8) as u16)
}

pub fn requested() -> (u16,u16) { preferences().0 }
pub fn requested_scale() -> u16 { preferences().1 }

pub(crate) fn desktop_mode() -> (u16,u16) {
    let (w,h)=requested();
    firmware_mode().filter(|&(width,height)|w>width || h>height).unwrap_or((w,h))
}

fn store(mode: (u16,u16), scale: u16) {
    let index = MODES.iter().position(|&size|size==mode).unwrap();
    PREFERENCES.store(index as u32 | u32::from(scale)<<8, Ordering::Relaxed);
}

pub fn load() {
    let mut data = [0;9];
    let length = crate::diskfs::file_size(PATH).unwrap_or(0);
    let recorded = if matches!(length,8|9) && crate::diskfs::read_at(PATH,0,&mut data[..length])==Ok(length) {
        if let Some((w,h,scale))=layout::decode_preferences(&data[..length]) {
            store((w,h),scale);
            return;
        }
        layout::decode(&data[..length])
    } else { None };
    let mut old_scale = [0;5];
    let scale = if crate::diskfs::file_size("/UISCALE.CFG")==Ok(5)
        && crate::diskfs::read_at("/UISCALE.CFG",0,&mut old_scale)==Ok(5) {
        layout::decode_scale(&old_scale).unwrap_or(100)
    } else { 100 };
    let (w,h)=recorded.unwrap_or_else(||firmware_mode().unwrap_or((800,600)));
    store((w,h),if layout::logical_size(w,h,scale).is_some() {scale} else {100});
}

fn allowed_modes() -> u32 {
    let Some((width,height))=firmware_mode() else {return (1<<MODES.len())-1;};
    let native=if crate::multiboot::efi_data_partition().is_some() {
        u32::from(crate::multiboot::efi_display_modes())
    } else {0};
    MODES.iter().enumerate().fold(native,|bits,(index,&(w,h))| {
        if w<=width && h<=height {bits | (1<<index)} else {bits}
    })
}

fn save(index: usize, scale: u16) -> crate::fat16::Result<()> {
    use crate::fat16::Error;
    let &(w,h)=MODES.get(index).ok_or(Error::InvalidName)?;
    if allowed_modes() & (1<<index)==0 || layout::logical_size(w,h,scale).is_none() {return Err(Error::InvalidName);}
    crate::diskfs::save_large(PATH,&layout::encode_preferences(w,h,scale))?;
    crate::diskfs::sync()?;
    store((w,h),scale);
    Ok(())
}

pub(crate) fn syscall(cs: u32, op: u32, value: u32, volume: u32) -> u32 {
    if crate::usermode::active_image(cs).is_none() {return u32::MAX;}
    match op {
        0 if value==0 && volume==0 => {
            let (mode,scale)=preferences();
            let index=MODES.iter().position(|&size|size==mode).unwrap_or(0);
            index as u32 | u32::from(scale)<<8 | allowed_modes()<<16
                | u32::from(firmware_mode().is_some() && !crate::diskfs::live_boot())<<21
        }
        1 if value<=0xffff => {
            if !crate::usermode::profile().allows(108,op) {return (-13i32) as u32;}
            if volume!=crate::diskfs::volume_epoch() {return (-116i32) as u32;}
            unsafe { core::arch::asm!("sti",options(nostack)); }
            let result=save((value & 255) as usize,(value >> 8) as u16);
            unsafe { core::arch::asm!("cli",options(nostack)); }
            result.map_or_else(|error|crate::files_api::error(error) as u32,|()|0)
        }
        _ => (-22i32) as u32,
    }
}

fn saved_message() {
    if firmware_mode().is_some() && !crate::diskfs::live_boot() {
        crate::println!("Saved. Reboot to apply a supported UEFI output mode.");
    } else {
        crate::println!("Saved. Restart the desktop to apply.");
    }
}

pub fn command(argument: &str) {
    let argument=argument.trim();
    if argument.is_empty() {
        if let Some((w,h))=firmware_mode() {crate::println!("UEFI output: {}x{}",w,h);}
        if crate::graphics::active() {crate::println!("Desktop resolution: {}x{}",layout::physical_width(),layout::physical_height());}
        let (w,h)=requested();
        crate::println!("Requested resolution: {}x{}",w,h);
        for (index,&(w,h)) in MODES.iter().enumerate() {
            if allowed_modes() & (1<<index)!=0 {crate::println!("  {}x{}",w,h);}
        }
        crate::println!("Use display WIDTHxHEIGHT to change it.");
        return;
    }
    let size=argument.split_once('x').and_then(|(w,h)|Some((w.parse::<u16>().ok()?,h.parse::<u16>().ok()?)));
    let Some(index)=MODES.iter().position(|&mode|Some(mode)==size)
        .filter(|&index|allowed_modes() & (1<<index)!=0) else {
        crate::println!("Unsupported size. Type display to list available resolutions.");return;
    };
    let (w,h)=MODES[index];
    let scale=requested_scale();
    let scale=if layout::logical_size(w,h,scale).is_some() {scale} else {100};
    match save(index,scale) {
        Ok(()) => saved_message(),
        Err(error) => crate::println!("Display preference was not saved: {}",error.message()),
    }
}

pub fn scale_command(argument: &str) {
    let argument=argument.trim().trim_end_matches('%');
    if argument.is_empty() {
        crate::println!("UI scale preference: {}%",requested_scale());
        if crate::graphics::active() {crate::println!("Active: {}% at {}x{} logical pixels",layout::scale(),layout::width(),layout::height());}
        crate::println!("Use uiscale 100, 125 or 150. Restart the desktop to apply.");
        return;
    }
    let Some(scale)=argument.parse::<u16>().ok().filter(|&n|layout::valid_scale(n)) else {
        crate::println!("Unsupported UI scale. Use 100, 125 or 150.");return;
    };
    let (w,h)=requested();
    if layout::logical_size(w,h,scale).is_none() {
        crate::println!("That scale leaves too little workspace at {}x{}. Choose a larger resolution first.",w,h);return;
    }
    let index=MODES.iter().position(|&mode|mode==(w,h)).unwrap();
    match save(index,scale) {
        Ok(()) => crate::println!("Saved {}%. Restart the desktop to apply.",scale),
        Err(error) => crate::println!("UI scale was not saved: {}",error.message()),
    }
}
