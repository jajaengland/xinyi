// Display backends: QEMU Bochs DISPI and BIOS VESA linear framebuffer.
// Register/BAR layout: https://www.qemu.org/docs/master/specs/standard-vga.html
// The kernel owns VRAM; user programs retain their supervisor-only VGA mapping.
use crate::{canvas::Canvas,loader::Frames};
use core::{arch::asm,ptr::{read_volatile,write_volatile}};
pub fn active()->bool {unsafe {(&*core::ptr::addr_of!(SESSION)).is_some()}}
pub fn backend() -> u8 {
    unsafe { (&*core::ptr::addr_of!(SESSION)).as_ref().map_or(0, |s| if s.native.is_some() { 2 } else { 1 }) }
}
pub fn width()->usize {crate::display_layout::width() as usize}
pub fn height()->usize {crate::display_layout::height() as usize}
fn physical_width()->usize {crate::display_layout::physical_width() as usize}
fn physical_height()->usize {crate::display_layout::physical_height() as usize}
const LEGACY_BYTES:usize=256*1024;
const MAX_ROW_BYTES: usize = crate::display_layout::MAX_WIDTH * 4;
unsafe fn input(port:u16)->u8 {let value:u8;asm!("in al, dx",in("dx")port,out("al")value,options(nomem,nostack,preserves_flags));value}
unsafe fn output(port:u16,value:u8) {asm!("out dx, al",in("dx")port,in("al")value,options(nomem,nostack,preserves_flags));}
unsafe fn get(port:u16,index:u8)->u8 {output(port,index);input(port+1)}
unsafe fn set(port:u16,index:u8,value:u8) {output(port,index);output(port+1,value);}
fn dispi(index:u16)->u16 {unsafe {asm!("out dx, ax",in("dx")0x1ceu16,in("ax")index,options(nomem,nostack,preserves_flags));
    let value:u16;asm!("in ax, dx",in("dx")0x1cfu16,out("ax")value,options(nomem,nostack,preserves_flags));value}}
fn set_dispi(index:u16,value:u16) {unsafe {asm!("out dx, ax",in("dx")0x1ceu16,in("ax")index,options(nomem,nostack,preserves_flags));
    asm!("out dx, ax",in("dx")0x1cfu16,in("ax")value,options(nomem,nostack,preserves_flags));}}
struct Registers {misc:u8,seq:[u8;5],crtc:[u8;25],gc:[u8;9],attr:[u8;21],palette:[u8;768],mask:u8,vbe:[u16;10]}
impl Registers {
    unsafe fn save()->Self {
        let mut r=Self{misc:input(0x3cc),seq:[0;5],crtc:[0;25],gc:[0;9],attr:[0;21],palette:[0;768],mask:input(0x3c6),vbe:[0;10]};
        for i in 0..5 {r.seq[i]=get(0x3c4,i as u8);}
        for i in 0..25 {r.crtc[i]=get(0x3d4,i as u8);}
        for i in 0..9 {r.gc[i]=get(0x3ce,i as u8);}
        for i in 0..21 {input(0x3da);output(0x3c0,i as u8);r.attr[i]=input(0x3c1);}
        input(0x3da);output(0x3c0,0x20);
        output(0x3c7,0);for value in &mut r.palette {*value=input(0x3c9);}
        for i in 1..10 {r.vbe[i]=dispi(i as u16);}
        r
    }
    unsafe fn restore(&self) {
        set_dispi(4,0);
        for i in [1,2,3,5,6,8,9] {set_dispi(i,self.vbe[i as usize]);}
        output(0x3c2,self.misc);
        set(0x3c4,0,1);for i in 1..5 {set(0x3c4,i as u8,self.seq[i]);}set(0x3c4,0,self.seq[0]);
        set(0x3d4,0x11,self.crtc[0x11]&0x7f);
        for i in 0..25 {set(0x3d4,i as u8,self.crtc[i]);}
        for i in 0..9 {set(0x3ce,i as u8,self.gc[i]);}
        output(0x3c6,self.mask);output(0x3c8,0);for &value in &self.palette {output(0x3c9,value);}
        for i in 0..21 {input(0x3da);output(0x3c0,i as u8);output(0x3c0,self.attr[i]);}
        input(0x3da);output(0x3c0,0x20);
    }
}
struct Session {base:u32,saved:Frames,back:Frames,presented:Option<Frames>,registers:Option<Registers>,font:Frames,native:Option<crate::vbe::Mode>,cursor:(usize,usize),visible:bool}
static mut SESSION:Option<Session>=None;
pub(crate) fn screenshot() -> Result<u16, crate::fat16::Error> {
    use crate::{diskfs, fat16::Error};
    let session = unsafe { (&*core::ptr::addr_of!(SESSION)).as_ref() }.ok_or(Error::InvalidVolume)?;
    let (width, height) = (width(), height());
    let shrink = (width * height).div_ceil(250_000);
    let scale = (1..).find(|n| n * n >= shrink).unwrap();
    let (w, h) = (width / scale, height / scale);
    let stride = (w * 3).next_multiple_of(4);
    let len = 54 + stride * h;
    let frames = Frames::new(len.div_ceil(4096)).ok_or(Error::OutOfMemory)?;
    let data = unsafe { core::slice::from_raw_parts_mut(frames.base() as *mut u8, len) };
    data.fill(0);
    data[..2].copy_from_slice(b"BM");
    for (at, value) in [(2,len),(10,54),(14,40),(18,w),(22,h),(34,stride*h)] {
        data[at..at+4].copy_from_slice(&(value as u32).to_le_bytes());
    }
    data[26] = 1;
    data[28] = 24;
    let pixels = unsafe { core::slice::from_raw_parts(session.back.base() as *const u32, width * height) };
    for row in 0..h {
        for x in 0..w {
            let color = pixels[((h - 1 - row) * scale) * width + x * scale].to_le_bytes();
            let at = 54 + row * stride + x * 3;
            data[at..at + 3].copy_from_slice(&color[..3]);
        }
    }
    for number in 1..=9999u16 {
        let mut path = *b"/SHOT0000.BMP";
        for (index, divisor) in [1000, 100, 10, 1].into_iter().enumerate() {
            path[5 + index] = b'0' + ((number / divisor) % 10) as u8;
        }
        let path = core::str::from_utf8(&path).unwrap();
        match diskfs::create(path) {
            Err(Error::Exists) => continue,
            Err(error) => return Err(error),
            Ok(()) => {
                if let Err(error) = diskfs::save_image(path, data) {
                    let _ = diskfs::delete(path);
                    return Err(error);
                }
                return Ok(number);
            }
        }
    }
    Err(Error::Exists)
}
fn device()->Option<u32> {
    for bus in 0u16..256 {for slot in 0..32 {
        if crate::pci::read(bus as u8,slot,0,0)!=0x11111234 {continue;}
        let command=crate::pci::read(bus as u8,slot,0,4);
        let bar=crate::pci::read(bus as u8,slot,0,0x10);
        let base=bar&!15;
        if command&3!=3||bar&7!=0||base<0x80000000||base.checked_add((physical_width()*physical_height()*4) as u32).is_none() {return None;}
        // No native framebuffer pages may overlap the allocator's user window.
        return Some(base);
    }}None
}
pub(crate) fn start()->Result<(),&'static str> {start_size(800,600)}
pub(crate) fn start_desktop()->Result<(),&'static str> {
    let (w,h)=crate::display::desktop_mode();
    match start_scaled(w,h,crate::display::requested_scale()) {Ok(())=>{crate::debug::write_fmt(format_args!("Display: active {}x{}, scale {}%, logical {}x{}\n",physical_width(),physical_height(),crate::display_layout::scale(),width(),height()));Ok(())},Err(e) if (w,h)!=(800,600)=>{
        crate::debug::write_fmt(format_args!("Display: {}x{} unavailable: {}; falling back to 800x600\n",w,h,e));
        start_size(800,600)
    },Err(e)=>Err(e)}
}
pub(crate) fn start_size(w:u16,h:u16)->Result<(),&'static str> {start_scaled(w,h,100)}
pub(crate) fn start_scaled(w:u16,h:u16,percent:u16)->Result<(),&'static str> {
    if unsafe {(*core::ptr::addr_of!(SESSION)).is_some()} {return Err("Graphics already active.");}
    let percent=if crate::display_layout::logical_size(w,h,percent).is_some() {percent}else {
        crate::debug::write_str("Display: scaling unavailable at this mode; using 100%\n");100
    };
    crate::display_layout::set_scaled(w,h,percent);
    if !crate::paging::status().enabled {return Err("Graphics requires protected paging.");}
    if let Some([_, _, base, width, height, pitch, rgb]) = crate::multiboot::efi_handoff() {
        if u32::from(w)>width || u32::from(h)>height { return Err("Desktop resolution exceeds the UEFI framebuffer."); }
        let saved = Frames::new(1).ok_or("Not enough memory for graphics.")?;
        let back = Frames::new((self::width()*self::height()*4).div_ceil(4096)).ok_or("Not enough memory for graphics.")?;
        // A RAM copy of the last presented scene lets the compositor skip
        // unchanged spans on the much slower firmware framebuffer.
        let presented = if percent == 100 {
            Frames::new((self::width() * self::height() * 4).div_ceil(4096))
        } else { None };
        if let Some(frame) = &presented {
            unsafe { core::ptr::write_bytes(frame.base() as *mut u8, 0xff, self::width() * self::height() * 4); }
        }
        let font = Frames::new(1).ok_or("Not enough memory for the font.")?;
        unsafe { core::ptr::copy_nonoverlapping(crate::ui_font::FONT.as_ptr(), font.base() as *mut u8, 4096); }
        let left=(width-u32::from(w))/2;
        let top=(height-u32::from(h))/2;
        if (u32::from(w),u32::from(h))!=(width,height) {
            let black=[0u8;MAX_ROW_BYTES];
            for y in 0..height {
                unsafe {copy_video(black.as_ptr(),(base+y*pitch) as *mut u8,width as usize * 4);}
            }
            crate::debug::write_fmt(format_args!("Display: centered {}x{} desktop in {}x{} UEFI output\n",w,h,width,height));
        }
        let base=base+top*pitch+left*4;
        let mode = crate::vbe::Mode { base, width: w, height: h, pitch, bpp: 32, number: if rgb == 0 { 0xffff } else { 0xfffe } };
        unsafe { SESSION = Some(Session { base, saved, back, presented, registers: None, font, native: Some(mode), cursor: (0,0), visible: false }); }
        crate::debug::write_str("Graphics: UEFI GOP framebuffer\n");
        return Ok(());
    }
    let Some(base)=device() else{return start_native();};
    if !(0xb0c2..=0xb0c5).contains(&dispi(0))||dispi(4)&1!=0 {return Err("Display is not in a supported text state.");}
    if dispi(10) as usize*65536<physical_width()*physical_height()*4 {return Err("Not enough video memory.");}
    let saved=Frames::new(LEGACY_BYTES/4096).ok_or("Not enough memory for text recovery.")?;
    let back=Frames::new((width()*height()*4).div_ceil(4096)).ok_or("Not enough memory for a back buffer.")?;
    let font=Frames::new(1).ok_or("Not enough memory for the bitmap font.")?;
    if unsafe {input(0x3cc)}&1==0 {return Err("Monochrome text mode is unsupported.");}
    let registers=unsafe {Registers::save()};
    if registers.seq[3]&0x3f!=0 {return Err("Non-default VGA font banks are unsupported.");}
    unsafe {for index in 0..LEGACY_BYTES {write_volatile((saved.base() as *mut u8).add(index),read_volatile((base as *const u8).add(index)));}}
    for glyph in 0..256 {for row in 0..16 {
        unsafe {write_volatile((font.base() as *mut u8).add(glyph*16+row),read_volatile((saved.base() as *const u8).add((glyph*32+row)*4+2)));}
    }}
    unsafe {*core::ptr::addr_of_mut!(SESSION)=Some(Session{base,saved,back,presented:None,registers:Some(registers),font,native:None,cursor:crate::vga::cursor_position(),visible:crate::vga::cursor_visible()});}
    set_dispi(4,0);set_dispi(1,physical_width() as u16);set_dispi(2,physical_height() as u16);set_dispi(3,32);
    set_dispi(6,physical_width() as u16);set_dispi(8,0);set_dispi(9,0);set_dispi(4,0xc1);
    if dispi(1)!=physical_width() as u16||dispi(2)!=physical_height() as u16||dispi(3)!=32||dispi(4)&1==0 {
        restore();return Err("The display refused the requested mode.");
    }
    Ok(())
}
fn start_native()->Result<(),&'static str> {
    let mode=crate::vbe::find_mode_for(physical_width() as u16,physical_height() as u16)?;
    let saved=Frames::new(1).ok_or("Not enough memory to save the text console.")?;
    let back=Frames::new((width()*height()*4).div_ceil(4096)).ok_or("Not enough memory for graphics.")?;
    let font=crate::vbe::font()?;
    unsafe {for index in 0..4000 {write_volatile((saved.base() as *mut u8).add(index),read_volatile((0xb8000 as *const u8).add(index)));}}
    unsafe {*core::ptr::addr_of_mut!(SESSION)=Some(Session{base:mode.base,saved,back,presented:None,registers:None,font,native:Some(mode),cursor:crate::vga::cursor_position(),visible:crate::vga::cursor_visible()});}
    if !crate::vbe::set_mode(mode) {restore();return Err("The BIOS refused the VESA graphics mode.");}
    crate::debug::write_fmt(format_args!("Graphics: BIOS VBE mode {:04x} base={:08x} pitch={} bpp={}\n",mode.number,mode.base,mode.pitch,mode.bpp));
    Ok(())
}
pub fn restore() {
    let session=unsafe {(*core::ptr::addr_of_mut!(SESSION)).take()};
    if crate::multiboot::efi_handoff().is_some() {
        crate::vga::repaint();
        return;
    }
    if let Some(session)=session {
        if session.native.is_some() {
            if crate::vbe::text_mode() {
                unsafe {for index in 0..4000 {write_volatile((0xb8000 as *mut u8).add(index),read_volatile((session.saved.base() as *const u8).add(index)));}}
                crate::vga::move_cursor(session.cursor.0,session.cursor.1);crate::vga::set_cursor_visible(session.visible);
            }else{crate::debug::write_str("BIOS text-mode restoration failed\n");}
        }else{
            set_dispi(4,0);
            unsafe {
                for index in 0..LEGACY_BYTES {write_volatile((session.base as *mut u8).add(index),read_volatile((session.saved.base() as *const u8).add(index)));}
                session.registers.as_ref().unwrap().restore();
            }
        }
    }
}
fn put_pixel(session:&Session,index:usize,color:u32) {
    let (x,y)=(index%width(),index/width());
    for py in crate::display_layout::edge(y,physical_height(),height())..crate::display_layout::edge(y+1,physical_height(),height()) {
        for px in crate::display_layout::edge(x,physical_width(),width())..crate::display_layout::edge(x+1,physical_width(),width()) {
            put_physical_pixel(session,py*physical_width()+px,color);
        }
    }
}
fn put_physical_pixel(session:&Session,index:usize,color:u32) {
    if let Some(mode)=session.native {
        let color = if mode.number == 0xffff { (color & 0xff00) | ((color & 255) << 16) | ((color >> 16) & 255) } else { color };
        let offset=(index/physical_width())*mode.pitch as usize+(index%physical_width())*(mode.bpp as usize/8);
        let address=(mode.base as *mut u8).wrapping_add(offset);
        unsafe {match mode.bpp {
            32=>write_volatile(address as *mut u32,color),
            24=>{write_volatile(address,color as u8);write_volatile(address.add(1),(color>>8) as u8);write_volatile(address.add(2),(color>>16) as u8);}
            16=>write_volatile(address as *mut u16,(((color>>19)&31)<<11|((color>>10)&63)<<5|((color>>3)&31)) as u16),
            _=>(),
        }}
    }else{unsafe {write_volatile((session.base as *mut u32).add(index),color);}}
}
fn draw_scene() {
    let session=unsafe {(&mut *core::ptr::addr_of_mut!(SESSION)).as_mut().unwrap()};
    let data=unsafe {core::slice::from_raw_parts_mut(session.back.base() as *mut u32,width()*height())};
    let font=unsafe {&*(session.font.base() as *const [u8;4096])};
    let mut canvas=Canvas::new(data,width(),height(),width()).unwrap();
    canvas.rect(0,0,width() as i32,height() as i32,0x176c70);
    canvas.rect(0,0,800,30,0xc4c4c4);canvas.rect(10,6,80,18,0xaaaaaa);
    canvas.text(22,7,0,b"XINYI",font);
    canvas.text(110,7,0x303030,b"Graphics foundation - keyboard demo",font);
    canvas.rect(108,88,600,450,0x10383a);canvas.rect(100,80,600,450,0xc4c4c4);
    canvas.rect(104,84,592,25,0x153e8e);canvas.text(115,89,0xffffff,b"Xinyi graphics test",font);
    canvas.rect(674,88,18,17,0xc4c4c4);canvas.text(679,89,0,b"X",font);
    canvas.text(122,125,0x202020,b"800 x 600 | 32-bit colour | RAM back buffer",font);
    canvas.text(122,150,0x202020,b"Pixels, triangles, lines and bitmap text",font);
    for (index,color) in [0xd95755,0x4bb76a,0x4a7fe0,0xecc653,0x8a63c9,0xeeeeee].iter().enumerate() {
        canvas.rect(125+index as i32*90,190,74,70,*color);
    }
    canvas.rect(122,282,554,170,0x202833);
    canvas.triangle((160,425),(235,300),(310,425),0xe5a34f,true);
    canvas.triangle((160,425),(235,300),(310,425),0xffdfb1,false);
    canvas.triangle((525,410),(570,330),(615,410),0x5865ac,true);
    canvas.triangle((475,430),(570,295),(650,430),0x8fe186,false);
    canvas.text(122,470,0x202020,b"ARROWS move the box. ESC returns to the shell.",font);
    canvas.text(122,495,0x202020,if session.native.is_some() {b"VESA BIOS framebuffer - hardware display path"}else{b"QEMU standard VGA framebuffer"},font);
    drop(canvas);
    for (index,&value) in data.iter().enumerate() {put_pixel(session,index,value);}
}
fn box_pixels(x:i32,y:i32,restore_background:bool) {
    let session=unsafe {(&*core::ptr::addr_of!(SESSION)).as_ref().unwrap()};
    // The RAM buffer contains the immutable scene, including triangles. Restore
    // only the old box footprint, then paint the new one directly to VRAM.
    for row in y as usize..y as usize+40 {for column in x as usize..x as usize+48 {
        let index=row*width()+column;
        let value=if restore_background {unsafe {read_volatile((session.back.base() as *const u32).add(index))}}else{0x58ccd0};
        put_pixel(session,index,value);
    }}
}
pub fn demo() {
    if let Err(message)=start() {crate::println!("{}",message);return;}
    crate::debug::write_str("Graphics: 800x600 active\n");
    crate::keyboard::clear_arrows();
    let(mut x,mut y)=(350,340);draw_scene();box_pixels(x,y,false);
    crate::debug::write_str("Graphics: frame ready\n");
    let mut last_move=crate::interrupts::timer_ticks();
    loop {
        let mut pressed=[false;4];let mut quit=false;
        for _ in 0..128 {
            if crate::keyboard::queued_scancodes()==0 {break;}
            let before=crate::keyboard::arrows_down();
            let key=crate::keyboard::poll_key();
            if key==Some(crate::keyboard::Key::Char('\u{1b}')) {quit=true;break;}
            let after=crate::keyboard::arrows_down();
            for i in 0..4 {pressed[i]|=after[i]&&!before[i];}
        }
        if quit {break;}
        let held=crate::keyboard::arrows_down();let now=crate::interrupts::timer_ticks();
        if pressed.iter().any(|&p|p)||now.wrapping_sub(last_move)>=2 {
            let directions=core::array::from_fn::<_,4,_>(|i|held[i]||pressed[i]);
            let nx=(x+(directions[3] as i32-directions[2] as i32)*8).clamp(124,626);
            let ny=(y+(directions[1] as i32-directions[0] as i32)*8).clamp(284,410);
            if nx!=x||ny!=y {box_pixels(x,y,true);box_pixels(nx,ny,false);x=nx;y=ny;}
            last_move=now;
        }
        crate::idle::wait_for_input();
    }
    crate::keyboard::clear_arrows();
    restore();crate::debug::write_str("Graphics: text mode restored\n");
    crate::println!("Returned to text mode.");
}

// The scene buffer never contains the pointer: erase it by copying its old
// footprint, then draw the arrow into VRAM. Both backends share this path.
// Transfer framebuffer spans in machine words. VESA's packed 24/16-bit rows
// are converted in RAM first, avoiding a separate MMIO write for each channel.
unsafe fn copy_video(source:*const u8,destination:*mut u8,length:usize) {
    let words=length/4;
    asm!("push esi", "mov esi, eax", "cld", "rep movsd", "pop esi",in("eax")source,inout("edi")destination=>_,inout("ecx")words=>_);
    for i in words*4..length {write_volatile(destination.add(i),core::ptr::read(source.add(i)));}
}
fn transfer_span(session:&Session,y:usize,left:usize,right:usize,row:&mut [u8;MAX_ROW_BYTES],force:bool) {
    if left>=right {return;}
    if crate::display_layout::scale()!=100 {transfer_scaled_span(session,y,left,right,row);return;}
    let count=right-left;
    let source=unsafe {(session.back.base() as *const u32).add(y*width()+left)};
    let Some(mode)=session.native else {unsafe {copy_video(source as *const u8,(session.base as *mut u8).add((y*width()+left)*4),count*4);}return;};
    let bytes=mode.bpp as usize/8;let destination=(mode.base as *mut u8).wrapping_add(y*mode.pitch as usize+left*bytes);
    if let Some(frame) = &session.presented {
        let previous = unsafe { core::slice::from_raw_parts_mut(
            (frame.base() as *mut u32).add(y * width() + left), count) };
        let pixels = unsafe { core::slice::from_raw_parts(source, count) };
        transfer_gop(pixels, previous, destination, mode.number == 0xffff, force, row);
        return;
    }
    if bytes==4 && mode.number != 0xffff {unsafe {copy_video(source as *const u8,destination,count*4);}return;}
    for x in 0..count {let color=unsafe {core::ptr::read(source.add(x))};let at=x*bytes;
        if bytes==4 {row[at..at+4].copy_from_slice(&gop_rgb(color).to_le_bytes());}
        else if bytes==3 {row[at]=color as u8;row[at+1]=(color>>8) as u8;row[at+2]=(color>>16) as u8;}
        else {let value=(((color>>19)&31)<<11|((color>>10)&63)<<5|((color>>3)&31)) as u16;row[at]=value as u8;row[at+1]=(value>>8) as u8;}
    }
    unsafe {copy_video(row.as_ptr(),destination,count*bytes);}
}
fn gop_rgb(color: u32) -> u32 {
    (color & 0xff00) | ((color & 255) << 16) | ((color >> 16) & 255)
}

fn transfer_gop(pixels: &[u32], previous: &mut [u32], dest: *mut u8, rgb: bool, force: bool, row: &mut [u8; MAX_ROW_BYTES]) {
    // Coalesce adjacent changed blocks into one write. Track only the scene,
    // so pointer restoration explicitly forces the two small footprints.
    const BLOCK: usize = 16;
    let end = pixels.len();
    let mut start = 0;
    while start < end {
        let next = (start + BLOCK).min(end);
        if !force && pixels[start..next] == previous[start..next]
            && !previous[start..next].contains(&u32::MAX) {
            start = next;
            continue;
        }
        let mut stop = next;
        while stop < end {
            let next = (stop + BLOCK).min(end);
            if !force && pixels[stop..next] == previous[stop..next]
                && !previous[stop..next].contains(&u32::MAX) { break; }
            stop = next;
        }
        let source = &pixels[start..stop];
        let bytes = source.len() * 4;
        let input = if rgb {
            for (out, &pixel) in row[..bytes].chunks_exact_mut(4).zip(source) {
                out.copy_from_slice(&gop_rgb(pixel).to_le_bytes());
            }
            row.as_ptr()
        } else { source.as_ptr().cast() };
        unsafe { copy_video(input, dest.add(start * 4), bytes); }
        previous[start..stop].copy_from_slice(source);
        start = stop;
    }
}

// Scale composition as one surface: the app ABI, font metrics, layout and
// hit testing all stay in logical pixels. No app can access the framebuffer.
fn transfer_scaled_span(session:&Session,y:usize,left:usize,right:usize,row:&mut [u8;MAX_ROW_BYTES]) {
    use crate::display_layout::{edge,sample};
    let (pw,ph)=(physical_width(),physical_height());let (lw,lh)=(width(),height());
    let (first,last)=(edge(left,pw,lw),edge(right,pw,lw));
    let bytes=session.native.map_or(4,|m|m.bpp as usize/8);
    let pitch=session.native.map_or(pw*4,|m|m.pitch as usize);
    for px in first..last {
        let color=unsafe {core::ptr::read((session.back.base() as *const u32).add(y*lw+sample(px,pw,lw)))};
        let at=(px-first)*bytes;
        if bytes==2 {
            let packed=(((color>>19)&31)<<11|((color>>10)&63)<<5|((color>>3)&31)) as u16;
            row[at..at+2].copy_from_slice(&packed.to_le_bytes());
        }else {
            let color = if session.native.is_some_and(|mode| mode.number == 0xffff) { gop_rgb(color) } else { color };
            row[at]=color as u8;row[at+1]=(color>>8) as u8;row[at+2]=(color>>16) as u8;
            if bytes==4 {row[at+3]=0;}
        }
    }
    for py in edge(y,ph,lh)..edge(y+1,ph,lh) {
        unsafe {copy_video(row.as_ptr(),(session.base as *mut u8).add(py*pitch+first*bytes),(last-first)*bytes);}
    }
}
fn present_area(x:i32,y:i32,w:i32,h:i32,cursor:Option<(i32,i32)>,force:bool) {
    if w<=0||h<=0 {return;}
    let session=unsafe {(&*core::ptr::addr_of!(SESSION)).as_ref().unwrap()};
    let left=x.clamp(0,width() as i32) as usize;let right=x.saturating_add(w).clamp(0,width() as i32) as usize;
    let mut buffer=[0u8;MAX_ROW_BYTES];
    for row in y.max(0)..y.saturating_add(h).min(height() as i32) {
        if let Some((cx,cy))=cursor {if row>=cy&&row<cy+POINTER_HEIGHT {
            transfer_span(session,row as usize,left,right.min(cx.max(0) as usize),&mut buffer,force);
            transfer_span(session,row as usize,left.max((cx+POINTER_WIDTH).max(0) as usize),right,&mut buffer,force);continue;
        }}
        transfer_span(session,row as usize,left,right,&mut buffer,force);
    }
}
pub(crate) fn present_rect(x:i32,y:i32,w:i32,h:i32) {present_area(x,y,w,h,None,true);}
pub(crate) fn paint(draw: impl FnOnce(&mut Canvas<'_>)) {
    let session = unsafe { (&*core::ptr::addr_of!(SESSION)).as_ref().unwrap() };
    let data = unsafe { core::slice::from_raw_parts_mut(session.back.base() as *mut u32, width()*height()) };
    draw(&mut Canvas::new(data, width(), height(), width()).unwrap());
}
pub(crate) fn present_guarded(x:i32,y:i32,w:i32,h:i32,cursor:(i32,i32)) {present_area(x,y,w,h,Some(cursor),false);}
// Place the new cursor first, then erase the old footprint without touching it.
// Subsequent window transfers exclude the new footprint, keeping it visible
// for the entire copy rather than hiding it until a large repaint finishes.
pub(crate) fn move_pointer(old:(i32,i32),new:(i32,i32)) {
    present_rect(new.0,new.1,POINTER_WIDTH,POINTER_HEIGHT);pointer(new.0,new.1);
    present_area(old.0,old.1,POINTER_WIDTH,POINTER_HEIGHT,Some(new),true);
}
// Include the shadow in both repaint and restoration bounds.
const POINTER_WIDTH:i32=17;
const POINTER_HEIGHT:i32=25;
const POINTER:[&[u8;16];21]=[
    b"B...............",b"BB..............",b"BWB.............",b"BWWB............",
    b"BWWWB...........",b"BWWWWB..........",b"BWWWWWB.........",b"BWWWWWWB........",
    b"BWWWWWWWB.......",b"BWWWWWWWWB......",b"BWWWWWWWWWB.....",b"BWWWWWWWWWWB....",
    b"BWWWWWWBBBBBB...",b"BWWWBWWB........",b"BWWB.BWWB.......",b"BWB..BWWB.......",
    b"BB....BWWB......",b"B.....BWWB......",b".......BWWB.....",b".......BWWB.....",
    b"........BB......",
];

const fn pointer_shadow() -> [[u8; POINTER_WIDTH as usize]; POINTER_HEIGHT as usize] {
    // A five-tap Gaussian approximation in each axis, centered two pixels
    // below and to the right of the arrow.
    let weights = [1, 4, 6, 4, 1];
    let mut mask = [[0; POINTER_WIDTH as usize]; POINTER_HEIGHT as usize];
    let mut y = 0;
    while y < mask.len() {
        let mut x = 0;
        while x < mask[y].len() {
            let mut weight = 0;
            let mut dy = 0;
            while dy < weights.len() && dy <= y {
                let mut dx = 0;
                while dx < weights.len() && dx <= x {
                    let (sx, sy) = (x - dx, y - dy);
                    if sy < POINTER.len() && sx < POINTER[sy].len() && POINTER[sy][sx] != b'.' {
                        weight += weights[dx] * weights[dy];
                    }
                    dx += 1;
                }
                dy += 1;
            }
            mask[y][x] = ((weight * 96 + 128) / 256) as u8;
            x += 1;
        }
        y += 1;
    }
    mask
}

const POINTER_SHADOW: [[u8; POINTER_WIDTH as usize]; POINTER_HEIGHT as usize] = pointer_shadow();

pub(crate) fn pointer(x:i32,y:i32) {
    let session=unsafe {(&*core::ptr::addr_of!(SESSION)).as_ref().unwrap()};
    let (width,height)=(width(),height());
    let background=unsafe {core::slice::from_raw_parts(session.back.base() as *const u32,width*height)};
    for (row,shadow) in POINTER_SHADOW.iter().enumerate() {for (column,&alpha) in shadow.iter().enumerate() {
        let(px,py)=(x+column as i32,y+row as i32);
        if px<0||py<0||px>=width as i32||py>=height as i32 {continue;}
        let index=py as usize*width+px as usize;
        let color=match POINTER.get(row).and_then(|pattern| pattern.get(column)).copied().unwrap_or(b'.') {
            b'W'=>0xffffff,
            b'B'=>0,
            _ if alpha != 0 => {
                let underlying=background[index];
                let keep = 256 - u32::from(alpha);
                let red_blue = (((underlying & 0xff00ff) * keep) >> 8) & 0xff00ff;
                let green = (((underlying & 0x00ff00) * keep) >> 8) & 0x00ff00;
                red_blue | green
            }
            _=>continue,
        };
        put_pixel(session,index,color);
    }}
}
fn bevel(canvas:&mut Canvas,x:i32,y:i32,w:i32,h:i32,pressed:bool) {
    canvas.rect(x,y,w,h,0xc4c4c4);
    let(light,dark)=if pressed {(0x404040,0xffffff)}else{(0xffffff,0x404040)};
    canvas.rect(x,y,w,2,light);canvas.rect(x,y,2,h,light);
    canvas.rect(x,y+h-2,w,2,dark);canvas.rect(x+w-2,y,2,h,dark);
}
fn mouse_scene(state:&crate::mouse_ui::State) {
    use crate::mouse_ui::{Target,MENU_W,MENU_H};
    let session=unsafe {(&*core::ptr::addr_of!(SESSION)).as_ref().unwrap()};
    let data=unsafe {core::slice::from_raw_parts_mut(session.back.base() as *mut u32,width()*height())};
    let font=&crate::ui_font::FONT;
    let mut canvas=Canvas::new(data,width(),height(),width()).unwrap();
    canvas.rect(0,0,width() as i32,height() as i32,0x000080);
    canvas.text(24,24,0xffffff,b"Xinyi mouse test",font);
    canvas.text(24,52,0xffffff,b"Left-click the buttons. Right-click for a menu. ESC exits.",font);
    for i in 0..2 {
        let pressed=state.capture==Some(Target::Button(i))&&state.hit()==Some(Target::Button(i));
        let x=260+i as i32*160;bevel(&mut canvas,x,240,120,44,pressed);
        let offset=if pressed {1}else{0};
        canvas.text(x+28+offset,254+offset,0,if i==0 {b"Button 1"}else{b"Button 2"},font);
    }
    let status=match state.last {Some(0)=>b"Button 1 clicked" as &[u8],Some(_)=>b"Button 2 clicked",None=>b"Ready - click either button"};
    canvas.text(24,520,0xffffff,status,font);
    for i in 0..2 {
        let mut digits=[b'0';10];let mut value=state.clicks[i];
        for digit in digits.iter_mut().rev() {*digit=b'0'+(value%10) as u8;value/=10;}
        let first=digits.iter().position(|&b|b!=b'0').unwrap_or(9);
        canvas.text(24+i as i32*220,548,0xffffff,if i==0 {b"Button 1:"}else{b"Button 2:"},font);
        canvas.text(104+i as i32*220,548,0xffffff,&digits[first..],font);
    }
    if let Some((x,y))=state.menu {
        bevel(&mut canvas,x,y,MENU_W,MENU_H,false);
        canvas.rect(x+4,y+35,MENU_W-8,1,0x808080);
        for i in 0..2 {
            let top=y+4+i as i32*36;let hover=state.hit()==Some(Target::Menu(i));
            if hover {canvas.rect(x+4,top,MENU_W-8,28,0x000080);}
            canvas.text(x+12,top+6,if hover {0xffffff}else{0},if i==0 {b"Reset clicks"}else{b"Close menu"},font);
        }
    }
}
pub fn mouse_demo() {
    if !crate::mouse::init() {crate::println!("PS/2 mouse unavailable (or initialization timed out).");return;}
    if let Err(message)=start() {crate::println!("{}",message);return;}
    let mut state=crate::mouse_ui::State::new(crate::mouse::discard());
    mouse_scene(&state);present_rect(0,0,800,600);pointer(state.x,state.y);
    crate::debug::write_str("Mouse: frame ready\n");
    loop {
        let mut quit=false;
        for _ in 0..128 {
            if crate::keyboard::queued_scancodes()==0 {break;}
            if crate::keyboard::poll_key()==Some(crate::keyboard::Key::Char('\u{1b}')) {quit=true;break;}
        }
        if quit {break;}
        for _ in 0..128 {
            let Some(event)=crate::mouse::poll() else{break;};
            let(old_x,old_y,old_menu,old_buttons)=(state.x,state.y,state.menu,state.buttons);
            let mut changed=state.update(event);
            if !event.lost&&event.buttons==old_buttons {for _ in 0..63 {
                if !crate::mouse::motion_before(event.buttons,crate::keyboard::next_order()) {break;}
                changed|=state.update(crate::mouse::poll().unwrap());
            }}
            if changed {mouse_scene(&state);}
            move_pointer((old_x,old_y),(state.x,state.y));
            if changed {
                let cursor=(state.x,state.y);
                present_guarded(250,230,300,64,cursor);present_guarded(24,520,752,48,cursor);
                for menu in [old_menu,state.menu].into_iter().flatten() {present_guarded(menu.0,menu.1,crate::mouse_ui::MENU_W,crate::mouse_ui::MENU_H,cursor);}
                crate::debug::write_fmt(format_args!("Mouse: ui clicks={}/{} menu={}\n",state.clicks[0],state.clicks[1],state.menu.is_some()));
            }
        }
        crate::idle::wait_for_pointer();
    }
    crate::mouse::discard();restore();
    crate::debug::write_str("Mouse: text mode restored\n");crate::println!("Returned to text mode.");
}

fn desktop_scene(state:&crate::desktop_ui::State,catalog:&crate::app_catalog::Catalog,message:&[u8]) {
    use crate::desktop_ui::{Target,MENU_W,MENU_H};
    let session=unsafe {(&*core::ptr::addr_of!(SESSION)).as_ref().unwrap()};
    let data=unsafe {core::slice::from_raw_parts_mut(session.back.base() as *mut u32,width()*height())};
    let font=&crate::ui_font::FONT;
    let mut canvas=Canvas::new(data,width(),height(),width()).unwrap();
    canvas.rect(0,0,width() as i32,height() as i32,crate::theme::get().desktop);
    canvas.text(24,40,0xffffff,b"Xinyi desktop test",font);
    canvas.text(24,64,0xffffff,b"Drag title bars. Click to focus. Right-click to restore windows.",font);
    canvas.rect(0,0,800,24,0xc4c4c4);canvas.rect(0,22,800,2,0xffffff);
    let apps=crate::desktop_ui::State::apps_button();
    bevel(&mut canvas,apps.x,apps.y,apps.w,apps.h,state.apps_open||(state.capture==Some(Target::AppsButton)&&state.hit()==Some(Target::AppsButton)));
    canvas.text(apps.x+16,apps.y+2,0,b"Apps",font);canvas.text(96,5,0,message,font);
    for &id in &state.order {
        let window=state.windows[id];if !window.visible {continue;}let r=window.rect;
        canvas.rect(r.x+6,r.y+6,r.w,r.h,0x000040);bevel(&mut canvas,r.x,r.y,r.w,r.h,false);
        let title=window.title();canvas.rect(title.x,title.y,title.w,title.h,if state.focus==Some(id) {crate::theme::get().title}else{0x707070});
        canvas.text(r.x+12,r.y+9,0xffffff,if id==0 {b"Buttons"}else{b"Welcome"},font);
        let close=window.close();let pressed=state.capture==Some(Target::Close(id))&&state.hit()==state.capture;
        bevel(&mut canvas,close.x,close.y,close.w,close.h,pressed);let d=if pressed {1}else{0};
        canvas.line((close.x+5+d,close.y+5+d),(close.x+12+d,close.y+12+d),0);
        canvas.line((close.x+12+d,close.y+5+d),(close.x+5+d,close.y+12+d),0);
        if id==0 {
            canvas.text(r.x+24,r.y+48,0,b"Each button counts its own clicks.",font);
            for i in 0..2 {
                let button=window.button(i);let pressed=state.capture==Some(Target::Button(i))&&state.hit()==state.capture;
                bevel(&mut canvas,button.x,button.y,button.w,button.h,pressed);let d=if pressed {1}else{0};
                canvas.text(button.x+32+d,button.y+10+d,0,if i==0 {b"Button 1"}else{b"Button 2"},font);
                canvas.text(button.x,button.y+60,0,if i==0 {b"Clicks 1:"}else{b"Clicks 2:"},font);
                let mut digits=[b'0';10];let mut value=state.clicks[i];
                for digit in digits.iter_mut().rev() {*digit=b'0'+(value%10) as u8;value/=10;}
                let first=digits.iter().position(|&b|b!=b'0').unwrap_or(9);
                canvas.text(button.x,button.y+80,0,&digits[first..],font);
            }
        }else {
            for (i,line) in [b"A small start for Xinyi's desktop." as &[u8],b"",b"Drag this title bar to move me.",b"Click a window to bring it forward.",b"Use X to close a window.",b"Right-click to restore both windows."].iter().enumerate() {
                canvas.text(r.x+16,r.y+48+i as i32*24,0,line,font);
            }
        }
    }
    if state.apps_open {
        let r=state.apps_menu();canvas.rect(r.x+6,r.y+6,r.w,r.h,0x000040);bevel(&mut canvas,r.x,r.y,r.w,r.h,false);
        if catalog.len==0 {canvas.text(r.x+12,r.y+8,0x707070,b"No applications",font);}
        for (i,entry) in catalog.entries[..catalog.len].iter().enumerate() {
            let y=r.y+4+i as i32*24;let hover=state.hit()==Some(Target::App(i));
            if hover {canvas.rect(r.x+4,y,r.w-8,24,0x153e8e);}
            canvas.text(r.x+12,y+4,if hover {0xffffff}else{0},&entry.label[..entry.label_len],font);
        }
    }
    if let Some((x,y))=state.menu {
        canvas.rect(x+6,y+6,MENU_W,MENU_H,0x000040);bevel(&mut canvas,x,y,MENU_W,MENU_H,false);
        canvas.rect(x+4,y+35,MENU_W-8,1,0x808080);
        for i in 0..2 {
            let top=y+4+i as i32*36;let hover=state.hit()==Some(Target::Menu(i));
            if hover {canvas.rect(x+4,top,MENU_W-8,28,crate::theme::get().desktop);}
            canvas.text(x+12,top+6,if hover {0xffffff}else{0},if i==0 {b"Restore windows"}else{b"Close menu"},font);
        }
    }
}
fn desktop_damage(old:&crate::desktop_ui::State,new:&crate::desktop_ui::State) {
    use crate::desktop_ui::{Rect,Target,MENU_W,MENU_H};
    let present=|rect:Rect| {present_guarded(rect.x,rect.y,rect.w,rect.h,(new.x,new.y));};
    for id in 0..2 {
        let(a,b)=(old.windows[id],new.windows[id]);
        if a!=b {
            match (a.visible,b.visible) {(true,true)=>present(a.bounds().union(b.bounds())),(true,false)=>present(a.bounds()),(false,true)=>present(b.bounds()),_=>()}
        }
        if old.focus!=new.focus&&b.visible {present(b.title());}
    }
    if old.order!=new.order {let top=new.windows[new.order[1]];if top.visible {present(top.bounds());}}
    if old.clicks!=new.clicks&&new.windows[0].visible {let r=new.windows[0].rect;present(Rect{x:r.x+16,y:r.y+136,w:r.w-32,h:52});}
    // Pressed controls may change on mouse-down/up or when dragging away.
    if old.capture!=new.capture||old.hit()!=new.hit() {
        for state in [old,new] {if let Some(target)=state.capture {
            match target {
                Target::Button(i) if state.windows[0].visible=>present(state.windows[0].button(i)),
                Target::Close(id) if state.windows[id].visible=>present(state.windows[id].close()),
                _=>(),
            }
        }}
    }
    if old.apps_open!=new.apps_open||old.capture!=new.capture {present(crate::desktop_ui::State::apps_button());}
    // Repair an old popup even when it was dismissed, then present the new one
    // last so a control/title repair cannot draw through it.
    for state in [old,new] {if state.apps_open {let r=state.apps_menu();present(Rect{w:r.w+6,h:r.h+6,..r});}}
    // Menus are composited last. Re-present even an unchanged menu after a
    // window/control repair so nothing can paint over this topmost overlay.
    for (x,y) in [old.menu,new.menu].into_iter().flatten() {present(Rect{x,y,w:MENU_W+6,h:MENU_H+6});}
}
pub fn desktop_demo() {
    if !crate::mouse::init() {crate::println!("PS/2 mouse unavailable (or initialization timed out).");return;}
    let mut state=crate::desktop_ui::State::new(crate::mouse::discard());let mut message=[b' ';72];
    let initial=b"Apps launches programs. ESC returns to the shell.";message[..initial.len()].copy_from_slice(initial);
    loop {
        let mut catalog=crate::app_catalog::Catalog::new();
        let result=crate::diskfs::list("/APPS",|name,_,directory|catalog.add(name,directory));catalog.sort();state.app_count=catalog.len;
        if result.is_err() {message.fill(b' ');let text=b"Apps unavailable. ESC returns to shell for disks/use.";message[..text.len()].copy_from_slice(text);}
        else if catalog.truncated {message.fill(b' ');let text=b"Showing first 16 .BIN files in /APPS.";message[..text.len()].copy_from_slice(text);}
        let Some(index)=desktop_session(&mut state,&catalog,&message) else{return;};
        let Some(entry)=catalog.entries.get(index).filter(|_|index<catalog.len) else{return;};
        let name=core::str::from_utf8(&entry.path[..entry.path_len]).unwrap();
        crate::debug::write_fmt(format_args!("Desktop: launch {}\n",name));
        let ok=crate::shell_commands::launch_program(name,"");message.fill(b' ');
        let prefix=if ok {b"Returned from " as &[u8]}else{b"Cannot launch "};message[..prefix.len()].copy_from_slice(prefix);
        let end=prefix.len()+entry.label_len;message[prefix.len()..end].copy_from_slice(&entry.label[..entry.label_len]);
        let suffix=if ok {b". Apps to run another." as &[u8]}else{b"; ESC shows details."};message[end..end+suffix.len()].copy_from_slice(suffix);
    }
}
fn desktop_session(state:&mut crate::desktop_ui::State,catalog:&crate::app_catalog::Catalog,message:&[u8])->Option<usize> {
    if let Err(reason)=start() {crate::println!("{}",reason);return None;}
    state.buttons=crate::mouse::discard();state.capture=None;state.launch=None;state.menu=None;state.apps_open=false;
    desktop_scene(state,catalog,message);present_rect(0,0,800,600);pointer(state.x,state.y);
    crate::debug::write_fmt(format_args!("Desktop: backbuffer={:08x}\n",unsafe {(&*core::ptr::addr_of!(SESSION)).as_ref().unwrap().back.base()}));
    crate::debug::write_fmt(format_args!("Desktop: session apps={} pos={},{};{},{} clicks={}/{}\n",catalog.len,state.windows[0].rect.x,state.windows[0].rect.y,state.windows[1].rect.x,state.windows[1].rect.y,state.clicks[0],state.clicks[1]));
    crate::debug::write_str("Desktop: frame ready\n");
    'desktop: loop {
        let mut quit=false;
        for _ in 0..128 {if crate::keyboard::queued_scancodes()==0 {break;}
            if crate::keyboard::poll_key()==Some(crate::keyboard::Key::Char('\u{1b}')) {quit=true;break;}
        }
        if quit {break;}
        for _ in 0..128 {
            let Some(event)=crate::mouse::poll() else{break;};let old=*state;
            let mut changed=state.update(event);
            if !event.lost&&event.buttons==old.buttons {for _ in 0..63 {
                if !crate::mouse::motion_before(event.buttons,crate::keyboard::next_order()) {break;}
                changed|=state.update(crate::mouse::poll().unwrap());
            }}
            if state.launch.is_some() {break 'desktop;}
            if changed {desktop_scene(state,catalog,message);}
            move_pointer((old.x,old.y),(state.x,state.y));
            if changed {
                desktop_damage(&old,state);
                crate::debug::write_fmt(format_args!("Desktop: windows={}/{} top={} clicks={}/{} pos={},{};{},{} menu={} apps={}\n",state.windows[0].visible,state.windows[1].visible,state.focus.map_or(9,|i|i),state.clicks[0],state.clicks[1],state.windows[0].rect.x,state.windows[0].rect.y,state.windows[1].rect.x,state.windows[1].rect.y,state.menu.is_some(),state.apps_open));
            }
        }
        crate::idle::wait_for_pointer();
    }
    let launch=state.launch.take();crate::mouse::discard();restore();crate::debug::write_str("Desktop: text mode restored\n");
    if launch.is_none() {crate::println!("Returned to text mode.");}launch
}

fn draw_title(c:&mut Canvas<'_>,state:&crate::app_window_ui::State,title:&[u8],blocks:Option<u32>) {
    use crate::canvas::text::{self,Font};
    let r=state.window.rect;
    let (x,right) = if state.minimizable {
        let last = if state.limits.is_some() {state.maximize_button()} else {state.minimize_button()};
        (last.x+last.w+8, r.x+r.w-4)
    } else { (r.x+12, if state.limits.is_some() { state.maximize_button().x } else { state.close_button().x }) };
    let available=(right-x-6).max(0) as u32;
    let ink=crate::theme_model::ink(if state.focused {crate::theme::get().title}else{0x707070});
    let reserved=if blocks.is_some() {available.min(80)}else{0};
    let budget=available-reserved;
    let suffix=[b" [isolated]" as &[u8],b" [media]",b" [RO]"].into_iter().find(|s|title.ends_with(s));
    if let Some(suffix)=suffix {
        let badge=text::width(suffix,Font::Ui).min(budget);
        let prefix=&title[..title.len()-suffix.len()];
        c.label(x,r.y+9,budget-badge,ink,prefix);
        let used=text::width(prefix,Font::Ui).min(budget-badge);
        c.label(x+used as i32,r.y+9,badge,ink,suffix);
    } else {c.label(x,r.y+9,budget,ink,title);}
    if let Some(mut n)=blocks {
        let mut label=[0;15];label[..5].copy_from_slice(b" I/O ");let mut start=15;
        loop {start-=1;label[start]=b'0'+(n%10) as u8;n/=10;if n==0 {break;}}
        label.copy_within(start..15,5);let length=5+15-start;
        c.label(x+budget as i32,r.y+9,reserved,ink,&label[..length]);
    }
}
pub(crate) fn app_scene(state:&crate::app_window_ui::State,title:&[u8],surface:&[u32]) {
    let session=unsafe {(&*core::ptr::addr_of!(SESSION)).as_ref().unwrap()};
    let data=unsafe {core::slice::from_raw_parts_mut(session.back.base() as *mut u32,width()*height())};
    let font=&crate::ui_font::FONT;let mut canvas=Canvas::new(data,width(),height(),width()).unwrap();
    canvas.rect(0,0,width() as i32,height() as i32,crate::theme::get().desktop);canvas.rect(0,0,800,24,0xc4c4c4);canvas.rect(0,22,800,2,0xffffff);
    canvas.text(12,5,0,b"Xinyi | Foreground application",font);
    let r=state.window.rect;canvas.rect(r.x+6,r.y+6,r.w,r.h,0x000040);bevel(&mut canvas,r.x,r.y,r.w,r.h,false);
    let bar=state.window.title();canvas.rect(bar.x,bar.y,bar.w,bar.h,if state.focused {crate::theme::get().title}else{0x707070});draw_title(&mut canvas,state,title,None);
    let close=state.window.close();bevel(&mut canvas,close.x,close.y,close.w,close.h,state.close_pressed());let d=if state.close_pressed() {1}else{0};
    canvas.line((close.x+5+d,close.y+5+d),(close.x+12+d,close.y+12+d),0);canvas.line((close.x+12+d,close.y+5+d),(close.x+5+d,close.y+12+d),0);
    drop(canvas);let client=state.client();
    copy_client(data,client,surface,crate::desktop_ui::Rect{x:0,y:0,w:width() as i32,h:height() as i32});
}

#[derive(Clone,Copy)]
pub(crate) struct WindowView<'a> {pub ui:crate::app_window_ui::State,pub notice:&'a crate::message_dialog::Notice,pub title:&'a[u8],pub pixels:&'a[u32],pub io_blocks:Option<u32>}
fn modern_window(c:&mut Canvas<'_>,view:&WindowView<'_>) {
    let s=&view.ui;let r=s.window.rect;let bar=s.title();
    c.rect(r.x+3,r.y+3,r.w,r.h,0x122333);crate::desktop_paint::relief(c,r,0xa3aebb,false);
    let title=if s.focused {crate::theme::get().title}else{0x536c80};crate::desktop_paint::relief(c,bar,title,false);draw_title(c,s,view.title,view.io_blocks);
    use crate::{desktop_paint::relief, desktop_ui::Rect};
    // Motif-style relief symbols: a horizontal bar, a small tile and a large tile.
    let mut control = |b: Rect, pressed: bool, w: i32, h: i32, inset: bool| {
        relief(c,b,title,pressed);
        let x = b.x + (b.w-w)/2 + i32::from(pressed);
        let y = b.y + (b.h-h)/2 + i32::from(pressed);
        relief(c,Rect{x,y,w,h},title,inset != pressed);
    };
    control(s.close_button(), s.close_pressed(), 14, 6, false);
    if s.minimizable { control(s.minimize_button(), s.minimize_pressed(), 6, 6, false); }
    if s.limits.is_some() { control(s.maximize_button(), s.maximize_pressed(), 12, 12, s.is_maximized()); }
}
pub(crate) fn multi_scene<const N:usize>(views:&[Option<WindowView<'_>>;N],order:&[usize;N],shell:Option<&crate::desktop_shell::Shell>,damage:crate::desktop_ui::Rect) {
    let session=unsafe {(&*core::ptr::addr_of!(SESSION)).as_ref().unwrap()};
    let data=unsafe {core::slice::from_raw_parts_mut(session.back.base() as *mut u32,width()*height())};let font=&crate::ui_font::FONT;
    if let Some(shell)=shell {let mut c=Canvas::new(data,width(),height(),width()).unwrap().clipped(damage.x,damage.y,damage.w,damage.h);crate::desktop_paint::background(&mut c,shell,crate::theme::get().desktop);}else {let mut c=Canvas::new(data,width(),height(),width()).unwrap().clipped(damage.x,damage.y,damage.w,damage.h);c.rect(0,0,width() as i32,height() as i32,crate::theme::get().desktop);c.text(24,40,crate::theme_model::ink(crate::theme::get().desktop),if shell.is_some() {b"Xinyi desktop"}else{b"Xinyi multitasking"},font);c.text(24,64,crate::theme_model::ink(crate::theme::get().desktop),shell.map_or(b"Drag windows. ESC exits demo. Ctrl+Alt+K stops focused app." as &[u8],|s|&s.message[..s.length]),font);c.rect(0,0,800,24,0xc4c4c4);c.rect(0,22,800,2,0xffffff);c.text(12,5,0,b"Independent programs | Keyboard goes to the focused window",font);}
    for &index in order {let Some(view)=views[index] else{continue;};if !view.ui.window.visible {continue;}let r=view.ui.window.rect;
        if shell.is_some() {let mut c=Canvas::new(data,width(),height(),width()).unwrap().clipped(damage.x,damage.y,damage.w,damage.h);modern_window(&mut c,&view);}else {let mut c=Canvas::new(data,width(),height(),width()).unwrap().clipped(damage.x,damage.y,damage.w,damage.h);c.rect(r.x+6,r.y+6,r.w,r.h,0x000040);bevel(&mut c,r.x,r.y,r.w,r.h,false);let bar=view.ui.title();c.rect(bar.x,bar.y,bar.w,bar.h,if view.ui.focused {crate::theme::get().title}else{0x707070});draw_title(&mut c,&view.ui,view.title,view.io_blocks);
        if view.ui.minimizable {let m=view.ui.minimize_button();bevel(&mut c,m.x,m.y,m.w,m.h,view.ui.minimize_pressed());c.rect(m.x+4,m.y+12,10,2,0);}
        if view.ui.limits.is_some(){let m=view.ui.maximize_button();bevel(&mut c,m.x,m.y,m.w,m.h,view.ui.maximize_pressed());let d=if view.ui.maximize_pressed(){1}else{0};if view.ui.is_maximized(){c.rect(m.x+7+d,m.y+4+d,8,8,0);c.rect(m.x+8+d,m.y+6+d,6,5,0xc4c4c4);}c.rect(m.x+4+d,m.y+6+d,9,8,0);c.rect(m.x+5+d,m.y+8+d,7,5,0xc4c4c4);}
        let close=view.ui.window.close();bevel(&mut c,close.x,close.y,close.w,close.h,view.ui.close_pressed());c.line((close.x+5,close.y+5),(close.x+12,close.y+12),0);c.line((close.x+12,close.y+5),(close.x+5,close.y+12),0);}

        let client=view.ui.client();copy_client(data,client,view.pixels,damage);{let mut c=Canvas::new(data,width(),height(),width()).unwrap().clipped(damage.x,damage.y,damage.w,damage.h);view.notice.paint(&mut c,client);}
        if view.ui.limits.is_some() && !view.ui.is_maximized(){let mut c=Canvas::new(data,width(),height(),width()).unwrap().clipped(damage.x,damage.y,damage.w,damage.h);let g=view.ui.grip();for d in [3,7,11]{c.line((g.x+13-d,g.y+13),(g.x+13,g.y+13-d),0x404040);}}
        if let Some(p)=view.ui.preview(){let mut c=Canvas::new(data,width(),height(),width()).unwrap().clipped(damage.x,damage.y,damage.w,damage.h);c.rect(p.x,p.y,p.w,2,0xffffff);c.rect(p.x,p.y,2,p.h,0xffffff);c.rect(p.x,p.y+p.h-2,p.w,2,0xffffff);c.rect(p.x+p.w-2,p.y,2,p.h,0xffffff);}

    }
    if let Some(shell)=shell {let mut c=Canvas::new(data,width(),height(),width()).unwrap().clipped(damage.x,damage.y,damage.w,damage.h);crate::desktop_paint::chrome(&mut c,shell);}

    {let mut c=Canvas::new(data,width(),height(),width()).unwrap().clipped(damage.x,damage.y,damage.w,damage.h);crate::multi_window::paint_drag(&mut c);}

}

pub(crate) fn terminal_cells(pixels:&mut[u32],width:usize,height:usize,cells:&[crate::pty_model::Cell;2720],rows:u64,cursor:Option<(usize,usize)>) {
 let colors=[0x000000,0x0000aa,0x00aa00,0x00aaaa,0xaa0000,0xaa00aa,0xaa5500,0xaaaaaa,0x555555,0x5555ff,0x55ff55,0x55ffff,0xff5555,0xff55ff,0xffff55,0xffffff];
 let session=unsafe {(&*core::ptr::addr_of!(SESSION)).as_ref().unwrap()};let font=unsafe {&*(session.font.base() as *const [u8;4096])};let mut canvas=Canvas::new(pixels,width,height,width).unwrap();
 for y in 0..height/16 {if rows&(1<<y)==0 {continue;}for x in 0..80 {let cell=cells[y*80+x];canvas.rect(x as i32*8,y as i32*16,8,16,colors[(cell.color>>4) as usize]);canvas.glyph(x as i32*8,y as i32*16,colors[(cell.color&15) as usize],cell.ch,font);}}
 if let Some((x,y))=cursor {if rows&(1<<y)!=0 {canvas.rect(x as i32*8,y as i32*16+14,8,2,colors[(cells[y*80+x].color&15) as usize]);}}
}

pub(crate) fn font_address()->u32 {unsafe {(&*core::ptr::addr_of!(SESSION)).as_ref().map_or(0,|s|s.font.base())}}

fn copy_client(data:&mut[u32],r:crate::desktop_ui::Rect,pixels:&[u32],damage:crate::desktop_ui::Rect) {
 let left=r.x.max(0).max(damage.x);
 let right=(r.x+r.w).min(width() as i32).min(damage.x.saturating_add(damage.w));
 let top=r.y.max(24).max(damage.y);
 let bottom=(r.y+r.h).min(height() as i32).min(damage.y.saturating_add(damage.h));
 if left>=right||top>=bottom{return;}let n=(right-left) as usize;
 for y in top..bottom {let dst=y as usize*width()+left as usize;let src=((y-r.y)*r.w+left-r.x) as usize;data[dst..dst+n].copy_from_slice(&pixels[src..src+n]);}
}

pub(crate) fn notice(notice:&crate::message_dialog::Notice,client:crate::desktop_ui::Rect){let session=unsafe{SESSION.as_ref().unwrap()};let data=unsafe{core::slice::from_raw_parts_mut(session.back.base() as *mut u32,width()*height())};let mut c=Canvas::new(data,width(),height(),width()).unwrap();notice.paint(&mut c,client);}
