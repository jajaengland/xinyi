//! Code-drawn desktop icons and chrome. All text uses shared proportional metrics.
use crate::{canvas::{Canvas,text::{self,Font}},desktop_shell::{Shell,Hit},desktop_ui::Rect};
pub const INK:u32=0x20384d;
pub const BORDER:u32=0x94aabb;
pub const PANEL:u32=0xf3f6f8;
pub const ACCENT:u32=0x8bd1cf;
const MUTED:u32=0x536c80;
fn mix(a:u32,b:u32,amount:u32)->u32 {
    let channel=|shift:u32| ->u32 {(((a>>shift)&255)*(100-amount)+((b>>shift)&255)*amount)/100};
    channel(16)<<16|channel(8)<<8|channel(0)
}
fn tint(color:u32)->u32 {mix(color,crate::theme_model::ink(color),12)}
// Small stepped corners stay crisp at every supported bitmap scale.
fn tile(c:&mut Canvas<'_>,r:Rect,color:u32) {
    c.rect(r.x+2,r.y,r.w-4,r.h,color);c.rect(r.x,r.y+2,r.w,r.h-4,color);
}
fn icon(c:&mut Canvas<'_>,x:i32,y:i32,size:i32,kind:usize) {
    let u=size/8;
    let colors=[0xe7b550,0x43879b,0x7191b9,0x83acc2,0xb38bc2,0x73ab8a,0x7694cf,0xc99875];
    let accent=colors[kind.min(7)];
    match kind {
        0=>{c.rect(x,y+u,3*u,u,accent);c.rect(x,y+2*u,8*u,5*u,accent);c.rect(x+u,y+3*u,7*u,4*u,0xf1ce7b);}
        1=>{c.rect(x,y+u,8*u,6*u,0x23465b);c.line((x+u,y+3*u),(x+2*u,y+4*u),0xb7e5ed);c.line((x+2*u,y+4*u),(x+u,y+5*u),0xb7e5ed);c.rect(x+4*u,y+5*u,2*u,u/2+1,0xb7e5ed);}
        2=>{c.rect(x+3*u,y,2*u,8*u,accent);c.rect(x,y+3*u,8*u,2*u,accent);c.rect(x+u,y+u,6*u,6*u,accent);c.rect(x+3*u,y+3*u,2*u,2*u,0xd9e7f1);}
        3=>{c.rect(x+u,y,6*u,8*u,0xe9f2f8);c.rect(x+u,y,6*u,u,accent);for i in [3,5,6] {c.rect(x+2*u,y+i*u,4*u,(u/2).max(1),0x6d93af);}}
        4=>{c.rect(x,y+3*u,2*u,2*u,accent);c.rect(x+2*u,y+2*u,u,4*u,accent);c.rect(x+3*u,y+u,u,6*u,accent);c.line((x+5*u,y+2*u),(x+6*u,y+3*u),accent);c.line((x+6*u,y+3*u),(x+6*u,y+5*u),accent);c.line((x+6*u,y+5*u),(x+5*u,y+6*u),accent);}
        5=>{c.rect(x,y+2*u,8*u,4*u,accent);c.rect(x+u,y+u,2*u,6*u,accent);c.rect(x+5*u,y+u,2*u,6*u,accent);c.rect(x+u,y+3*u,2*u,u,0x244c43);c.rect(x+5*u,y+3*u,u,u,0xe4f1eb);c.rect(x+6*u,y+4*u,u,u,0xe4f1eb);}
        6=>{c.rect(x,y,8*u,8*u,accent);c.label(x+u,y+(size-16)/2,(size-2*u) as u32,0xffffff,b"Aa");}
        _=>{c.rect(x+u,y+u,6*u,6*u,accent);c.rect(x+2*u,y+2*u,4*u,4*u,0xf1d5bb);for i in [2,4,6] {c.rect(x+i*u,y,u,8*u,accent);c.rect(x,y+i*u,8*u,u,accent);}}
    }
}
pub fn relief(c:&mut Canvas<'_>,r:Rect,color:u32,pressed:bool) {
    let light=mix(color,0xffffff,52);
    let dark=mix(color,0,57);
    let (top,bottom)=if pressed {(dark,light)}else{(light,dark)};
    c.rect(r.x,r.y,r.w,r.h,color);
    c.rect(r.x,r.y,r.w,2,top);
    c.rect(r.x,r.y,2,r.h,top);
    c.rect(r.x,r.y+r.h-2,r.w,2,bottom);
    c.rect(r.x+r.w-2,r.y,2,r.h,bottom);
}
fn button(c:&mut Canvas<'_>,r:Rect,active:bool,hover:bool) {
    relief(c,r,if active {0x20565c}else if hover {0x536981}else{0x43536b},active);
}
pub fn background(c:&mut Canvas<'_>,s:&Shell,color:u32) {
    c.rect(0,0,crate::display_layout::width(),Shell::work_area().h,color);
    let image=crate::wallpaper::paint(c);
    let subtle=tint(color);
    let (w,h)=(crate::display_layout::width(),Shell::work_area().h);
    // Quiet diagonal bands follow the work area rather than a fixed resolution.
    if !image {
        let band = mix(color, 0x8bd1cf, 7);
        let accent = mix(color, 0x8bd1cf, 3);
        for y in c.visible_rows().take_while(|&y| y < h) {
        let x=w*2/3+(y-h/2)/3;
        c.rect(x,y,w/7,1,band);
        c.rect(x+w/7,y,w/9,1,accent);
    }
    }
    let ink=if image{0xffffff}else{crate::theme_model::ink(color)};
    let r=Shell::root();if s.hit()==Some(Hit::Root){tile(c,r,subtle);c.rect(r.x+30,r.y+r.h-4,36,2,ACCENT);}
    icon(c,r.x+28,r.y+8,40,0);if image{c.rect(r.x,r.y+58,96,20,0x20364f);}c.label(r.x+35,r.y+60,61,ink,b"Root");
    for i in 0..s.file_count {
        let e=&s.files[i];let r=s.file_rect(i);
        if s.selection&(1<<i)!=0||s.hit()==Some(Hit::Desktop(i)) {tile(c,r,subtle);if s.selection&(1<<i)!=0 {c.rect(r.x+2,r.y+10,2,r.h-20,ACCENT);}}
        let app=s.links[i].and_then(|label|s.linked_app(label)).map(|index| &s.catalog.entries[index]);
        icon(c,r.x+28,r.y+8,40,app.map_or(if e.folder {0}else{3}, |entry| entry.icon as usize));
        if s.links[i].is_some() {
            c.rect(r.x+28,r.y+38,12,12,0x203e52);
            c.line((r.x+30,r.y+47),(r.x+37,r.y+40),0xffffff);
            c.line((r.x+32,r.y+40),(r.x+37,r.y+40),0xffffff);
            c.line((r.x+37,r.y+40),(r.x+37,r.y+45),0xffffff);
        }
        let label=app.map_or(&e.name[..e.length], |entry| entry.title());let width=text::width(label,Font::Ui).min(92);
        if image{c.rect(r.x,r.y+58,96,20,0x20364f);}c.label(r.x+(96-width as i32)/2,r.y+60,92,ink,label);
    }
}
pub fn chrome(c:&mut Canvas<'_>,s:&Shell) {
    relief(c,Shell::bar(),0x343e54,false);
    for desk in 0..crate::desktop_shell::DESKS {
        let r = Shell::pager(desk);
        let active = s.desk == desk;
        button(c,r,active,s.hit()==Some(Hit::Desk(desk)));
        c.label(r.x+7,r.y+3,12,0xffffff,&[b'1'+desk as u8]);
        let mut n=0;
        for (i,task) in s.tasks.iter().enumerate() {
            if task.is_some() && s.task_desks[i]==desk {
                c.rect(r.x+19+(n%4)*6,r.y+5+(n/4)*6,4,4,0xffd388);
                n+=1;
            }
        }
    }
    let r=Shell::apps();button(c,r,s.open,s.hit()==Some(Hit::Apps));
    for (dx,dy) in [(7,11),(14,11),(7,18),(14,18)] {c.rect(r.x+dx,r.y+dy,5,5,ACCENT);}
    c.label(r.x+25,r.y+10,35,0xffffff,b"Apps");
    let r=Shell::terminal();
    button(c,r,s.capture==Some(Hit::Terminal),s.hit()==Some(Hit::Terminal));
    icon(c,r.x+4,r.y+6,24,1);
    for (i,t) in s.tasks.iter().enumerate() {
        let Some(t)=t else {continue;};let r=s.task(i);let center=r.y+(r.h-16)/2;let active=s.focused==Some(t.pid);
        button(c,r,active,s.hit()==Some(Hit::Task(i)));
        let entry=s.find(&t.name[..t.length]).map(|i|&s.catalog.entries[i]);
        let duplicate=s.tasks.iter().flatten().any(|other|other.pid!=t.pid && other.name==t.name);
        if duplicate {
            let mut digits=[0;10];
            c.label(r.x+5,center,22,0xffd388,decimal(t.pid,&mut digits));
        } else {
            icon(c,r.x+8,center,16,entry.map_or(3,|e|e.icon as usize));
        }
        let title=entry.map_or(&t.name[..t.length],|e|e.title());
        let remote = s.task_desks[i]!=s.desk;
        c.label(r.x+28,center,(r.w-if remote {45}else{32}) as u32,if remote {0xc4ccda}else{0xffffff},title);
        if remote { c.label(r.x+r.w-13,center,10,0xffd388,&[b'1'+s.task_desks[i] as u8]); }

    }
    let r=Shell::sound();button(c,r,s.sound_open,s.hit()==Some(Hit::Sound));icon(c,r.x+6,r.y+4,24,4);
    if s.volume==0 {c.line((r.x+6,r.y+6),(r.x+29,r.y+25),0xf3b2a7);}
    c.label(Shell::bar().w-160,Shell::bar().y+14,72,0xffffff,&s.clock);let full=s.tasks.iter().all(Option::is_some);
    c.label(Shell::bar().w-160,Shell::bar().y+32,78,if full {0xffd388}else{0xaec3d4},
        if full {b"8/8 windows"} else {b"Local"});
    let r=Shell::exit();button(c,r,false,s.hit()==Some(Hit::Exit));c.label(r.x+16,r.y+8,44,0xffffff,b"Shell");
    if s.open {
        let r=s.menu();c.rect(r.x+4,r.y+4,r.w,r.h,0x102333);c.rect(r.x,r.y,r.w,r.h,BORDER);c.rect(r.x+1,r.y+1,r.w-2,r.h-2,PANEL);
        c.rect(r.x+1,r.y+1,r.w-2,50,0x203e52);c.rect(r.x+16,r.y+38,32,2,ACCENT);c.label(r.x+16,r.y+12,116,0xffffff,b"Applications");
        if s.usb_mounted {
            let b = s.eject_button();
            button(c, b, false, s.hit() == Some(Hit::EjectUsb));
            c.label(b.x + 8, b.y + 6, (b.w - 16) as u32, 0xffffff, b"Eject USB");
        }
        for h in [Hit::Shutdown,Hit::Restart]{let b=s.power_button(h);button(c,b,false,s.hit()==Some(h));c.label(b.x+8,b.y+6,(b.w-16) as u32,0xffffff,if h==Hit::Shutdown{b"Shut down"}else{b"Restart"});}
        c.rect(r.x+16,r.y+56,r.w-32,28,0x759daa);c.rect(r.x+17,r.y+57,r.w-34,26,0xffffff);
        let label=if s.query_len==0 {b"Type to find an app..." as &[u8]}else{&s.query[..s.query_len]};
        c.label(r.x+24,r.y+62,(r.w-52) as u32,if s.query_len==0 {MUTED}else{INK},label);
        if s.query_len>0 {let x=r.x+24+text::width(label,Font::Ui) as i32;c.rect(x,r.y+62,1,16,0x2f78aa);}
        let(items,n)=s.filtered();
        if n==0 {c.paragraph(r.x+24,r.y+110,(r.w-48) as u32,64,MUTED,b"No applications match. Try a shorter name.");}
        for (slot,&index) in items[s.visible_apps(n)].iter().enumerate() {
            let entry=&s.catalog.entries[index];let card=s.card(slot);
            let selected=s.menu_selection.map_or(s.hit()==Some(Hit::App(index)),|selected|selected==index);
            tile(c,Rect{w:card.w-3,h:card.h-3,..card},if selected {0xdceef0}else{0xffffff});
            if selected {c.rect(card.x,card.y+5,2,card.h-13,0x367c85);}
            icon(c,card.x+8,card.y+8,24,entry.icon as usize);
            let mut version=[b'0';11];let mut value=entry.version;
            for i in (1..11).rev() {version[i]+= (value%10) as u8;value/=10;}
            let at=version[1..].iter().position(|b|*b!=b'0').map_or(10,|i|i+1);version[at-1]=b'v';
            let label=&version[at-1..];let vw=if entry.version>0 {text::width(label,Font::Ui) as i32+8}else{0};
            c.label(card.x+42,card.y+3,(card.w-48-vw) as u32,INK,entry.title());
            if vw>0 {c.label(card.x+card.w-vw,card.y+3,vw as u32,MUTED,label);}
            c.label(card.x+42,card.y+21,(card.w-48) as u32,MUTED,entry.description());
        }
        if let Some((track, thumb)) = s.scrollbar(n) {
            c.rect(track.x, track.y, track.w, track.h, 0xe0e8ed);
            let active = s.capture == Some(Hit::AppScroll) || s.hit() == Some(Hit::AppScroll);
            c.rect(thumb.x + 2, thumb.y, thumb.w - 4, thumb.h, if active { 0x367c85 } else { 0x6b8a9d });
        }
        c.label(r.x+16,r.y+r.h-20,(r.w-32) as u32,MUTED,if s.length>0 {&s.message[..s.length]}else if s.catalog.truncated {b"Catalog full: first 64 apps shown"}else{b"Enter opens  |  Arrows select  |  Escape closes"});
    }
    if s.open {if let Some(restart)=s.power {let r=s.menu();let d=Rect{x:r.x+24,y:r.y+132,w:432,h:204};c.rect(d.x+4,d.y+4,d.w,d.h,0x102333);c.rect(d.x,d.y,d.w,d.h,0xf3f6f8);c.rect(d.x,d.y,d.w,30,0x203e52);c.label(d.x+12,d.y+7,408,0xffffff,if restart{b"Restart Xinyi?"}else{b"Shut down Xinyi?"});c.paragraph(d.x+16,d.y+48,400,80,INK,b"All running applications will close. Unsaved work will be lost. Save your work before continuing.");for h in [Hit::PowerConfirm,Hit::PowerCancel]{let b=s.power_button(h);button(c,b,(h==Hit::PowerConfirm)==s.power_confirm_focus,s.hit()==Some(h));c.label(b.x+10,b.y+6,(b.w-20) as u32,0xffffff,if h==Hit::PowerCancel{b"Cancel (Esc)"}else if restart{b"Restart (Y)"}else{b"Shut down (Y)"});}}}
    if s.sound_open {
        let r=Shell::sound_panel();c.rect(r.x+3,r.y+3,r.w,r.h,0x102333);c.rect(r.x,r.y,r.w,r.h,BORDER);c.rect(r.x+1,r.y+1,r.w-2,r.h-2,PANEL);
        c.label(r.x+12,r.y+12,190,INK,b"System sounds");
        let percent=[b'0'+(s.volume/100) as u8,b'0'+(s.volume/10%10) as u8,b'0'+(s.volume%10) as u8,b'%'];
        c.label(r.x+12,r.y+38,180,MUTED,&percent);c.rect(r.x+12,r.y+62,196,4,0xd3dfe8);c.rect(r.x+12,r.y+62,(s.volume*196/100) as i32,4,0x357da9);
        for (hit,label) in [(Hit::Less,b"-" as &[u8]),(Hit::More,b"+"),(Hit::Mute,if s.volume==0 {b"On"}else{b"Mute"})] {
            let b=Shell::volume_button(hit);c.rect(b.x,b.y,b.w,b.h,if s.hit()==Some(hit){0xc6dfef}else{0xe0eaf2});c.label(b.x+8,b.y+7,(b.w-12) as u32,INK,label);
        }
    }
    if let Some(r)=s.context_rect() {
        c.rect(r.x+3,r.y+3,r.w,r.h,0x102333);
        relief(c,r,0xc2cad4,false);
        let root: [&[u8];7]=[b"Terminal",b"Applications...",b"Show / restore desktop",b"Open Desktop",b"Paste",b"Reset icon positions",if s.pointer_focus {b"[x] Focus follows mouse"} else {b"[ ] Focus follows mouse"}];
        let file: [&[u8];5]=[b"Open",b"Reset icon positions",b"Copy",b"Cut",b"Recycle"];
        for row in 0..(r.h/30) as usize {let y=r.y+row as i32*30;
            let selected=s.context_row.map_or(s.hit()==Some(Hit::DesktopMenu(row)), |focused| focused == row);
            if selected {c.rect(r.x+3,y+3,r.w-6,24,0x20565c);}
            let label=if s.context.unwrap().2.is_none(){root[row]}else{file[row]};
            c.label(r.x+10,y+7,156,if selected {0xffffff}else{INK},label);
        }
    }
    if let Some(index)=s.app_drag {
        let entry=&s.catalog.entries[index];
        let x=(s.x+16).min(Shell::work_area().w-144);
        let y=(s.y+18).min(Shell::work_area().h-32);
        let color=if s.shortcut_drop() {0x245f53}else{0x536477};
        tile(c,Rect{x,y,w:140,h:30},color);
        icon(c,x+6,y+6,16,entry.icon as usize);
        c.label(x+29,y+7,106,0xffffff,entry.title());
    }
    if s.shortcuts {
        desktop_panel(c, s);
    }

}

fn decimal(mut value: u32, digits: &mut [u8; 10]) -> &[u8] {
    let mut end = digits.len();
    loop {
        end -= 1;
        digits[end] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 { return &digits[end..]; }
    }
}

fn desktop_panel(c: &mut Canvas<'_>, s: &Shell) {
    let r = Shell::panel_rect();
    c.rect(r.x, r.y, r.w, r.h, PANEL);
    c.rect(r.x, r.y, r.w, 38, 0x203e52);
    c.label(r.x+16, r.y+10, 420, 0xffffff, b"Keyboard shortcuts");
    c.label(r.x+r.w-92,r.y+10,84,0xffffff,b"Esc closes");
    {
        let query = &s.query[..s.query_len];
        c.rect(r.x+16,r.y+46,r.w-32,26,0xffffff);
        c.label(r.x+24,r.y+51,480,INK,if query.is_empty() { b"Type to filter shortcuts" } else { query });
        let shortcuts: [&[u8]; 14] = [
            b"Ctrl+Alt+Left / Right   Switch workspace",
            b"Shift+click workspace   Move focused window there",
            b"Alt+drag   Move window from inside",
            b"Super or Ctrl+Esc   Open Apps", b"Super+E   Open Files", b"Super+D   Show or restore desktop",
            b"Super+Left / Right   Snap window", b"Super+Up / Down   Maximise or restore",
            b"Alt+Tab   Switch windows", b"Alt+F4   Close window", b"Print Screen   Save screenshot",
            b"Ctrl+Shift+Esc   Monitor", b"Ctrl+L   Edit the address in Files",
            b"Ctrl+F / Ctrl+H   Find or replace in Notepad",
        ];
        let mut y = r.y+82;
        for line in shortcuts {
            if query.is_empty() || line.windows(query.len()).any(|part| part.eq_ignore_ascii_case(query)) {
                c.label(r.x+24,y,480,INK,line);
                y += 18;
            }
        }
        if y == r.y+82 { c.label(r.x+24,y,480,MUTED,b"No matching shortcuts"); }
    }
}
