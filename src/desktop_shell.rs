//! Desktop layout and captured launcher/task controls. No hardware or allocation.
use crate::{app_catalog::Catalog,desktop_ui::Rect};
pub fn taskbar_y()->i32 {crate::display_layout::taskbar()}
pub const QUERY:usize=24;
pub use crate::key_codes::{SUPER_KEY, SUPER_FILES, SUPER_DESKTOP};
const APP_ROWS: usize = 8;
#[derive(Clone,Copy)]
pub struct Task {pub pid:u32,pub name:[u8;8],pub length:usize}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Hit {Terminal,Desk(usize),EjectUsb,Shutdown,Restart,PowerConfirm,PowerCancel,AppScroll,Apps,App(usize),Root,Desktop(usize),DesktopMenu(usize),Task(usize),Exit,Sound,Less,More,Mute}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Action {Desk(usize,bool),ShowDesktop,EjectUsb,Power(bool),Launch(usize),CreateShortcut(usize,usize),OpenRoot,OpenDesktop(usize),FileAction(u8),Focus(u32),Exit,Volume(u32)}
#[derive(Clone,Copy,PartialEq,Eq)]
pub struct DesktopEntry {pub name:[u8;12],pub length:usize,pub folder:bool}
impl DesktopEntry {pub const EMPTY:Self=Self{name:[0;12],length:0,folder:false};}
pub const DESKS: usize = 4;
pub const TASKS: usize = 8;
pub struct Shell {
    pub desk: usize,
    pub pointer_focus: bool,
    pub task_desks: [usize; TASKS],
    pub keyboard:bool,nav_anchor:Option<usize>,pub selection:u32,pub modifiers:u32,gesture_modifiers:u32,toggle:Option<usize>,pub context:Option<(i32,i32,Option<usize>)>,pub layout_loaded:bool,pub layout_dirty:bool,pub slots:[u8;20],pub files:[DesktopEntry;20],pub file_count:usize,pub file_volume:u32,pub selected:Option<usize>,pub press:(i32,i32),
    pub catalog:Catalog,pub tasks:[Option<Task>;TASKS],pub focused:Option<u32>,
    pub app_row: usize,
    app_scroll_grab: i32,
    pub usb_mounted: bool,
    pub shortcuts:bool,
    pub context_row: Option<usize>,
    pub power_confirm_focus: bool,
    pub app_drag: Option<usize>,
    pub links: [Option<[u8; 8]>; 20],
    pub power:Option<bool>,pub open:bool,pub sound_open:bool,pub capture:Option<Hit>,pub menu_selection:Option<usize>,
    pub query:[u8;QUERY],pub query_len:usize,pub volume:u32,pub clock:[u8;5],
    pub background:bool,pub x:i32,pub y:i32,buttons:u8,blocked:bool,
    pub message:[u8;88],pub length:usize,
}
impl Shell {
    pub const fn new()->Self {Self{desk:0,pointer_focus:false,task_desks:[0;TASKS],keyboard:true,nav_anchor:None,selection:0,modifiers:0,gesture_modifiers:0,toggle:None,context:None,layout_loaded:false,layout_dirty:false,slots:[0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19],files:[DesktopEntry::EMPTY;20],file_count:0,file_volume:0,selected:None,press:(0,0),catalog:Catalog::new(),tasks:[None;TASKS],focused:None,app_row:0,app_scroll_grab:0,app_drag:None,links:[None;20],power:None,open:false,
        sound_open:false,capture:None,menu_selection:None,query:[0;QUERY],query_len:0,usb_mounted:false,
        shortcuts:false,context_row:None,power_confirm_focus:false,
        volume:60,clock:*b"--:--",background:true,x:400,y:300,buttons:0,blocked:false,message:[0;88],length:0}}
    pub fn status(&mut self,text:&[u8]) {self.length=text.len().min(88);self.message[..self.length].copy_from_slice(&text[..self.length]);}
    pub fn work_area()->Rect {Rect{x:0,y:0,w:crate::display_layout::width(),h:taskbar_y()}}
    pub fn panel_rect() -> Rect {
        let area = Self::work_area();
        Rect { x: (area.w - 528)/2, y: (area.h - 348)/2, w: 528, h: 348 }
    }
    pub fn bar()->Rect {Rect{x:0,y:taskbar_y(),w:crate::display_layout::width(),h:crate::display_layout::height()-taskbar_y()}}
    pub fn apps()->Rect {Rect{x:6,y:taskbar_y()+12,w:63,h:36}}
    pub fn terminal()->Rect { Rect{x:71,y:taskbar_y()+12,w:32,h:36} }
    pub fn task(&self,i:usize)->Rect {
        let space = Self::sound().x - 108 - 104;
        let expanded = self.tasks[TASKS/2..].iter().any(Option::is_some);
        let compact = expanded && space < 88 * TASKS as i32;
        let cols = if expanded && !compact { TASKS } else { TASKS/2 };
        let stride = (space / cols as i32).min(136);
        let (y,h) = if compact { (4 + (i/cols) as i32*25,24) } else { (12,36) };
        Rect{x:108+(i%cols) as i32*stride,y:taskbar_y()+y,w:stride-4,h}
    }
    pub fn pager(i:usize)->Rect {
        Rect{x:Self::sound().x-101+(i%2) as i32*48,y:taskbar_y()+6+(i/2) as i32*23,w:46,h:21}
    }
    pub fn exit()->Rect {Rect{x:crate::display_layout::width()-76,y:taskbar_y()+16,w:64,h:32}}
    pub fn sound()->Rect {Rect{x:crate::display_layout::width()-220,y:taskbar_y()+16,w:36,h:32}}
    pub fn sound_panel()->Rect {Rect{x:crate::display_layout::width()-232,y:taskbar_y()-124,w:220,h:124}}
    pub fn volume_button(hit:Hit)->Rect {Rect{x:match hit {Hit::Less=>crate::display_layout::width()-220,Hit::More=>crate::display_layout::width()-168,_=>crate::display_layout::width()-116},y:taskbar_y()-46,w:44,h:30}}
    pub fn root()->Rect {Rect{x:20,y:24,w:96,h:88}}
    pub fn desktop_file(i:usize)->Rect {Rect{x:132+(i/5) as i32*104,y:24+(i%5) as i32*104,w:96,h:88}}
    pub fn file_rect(&self,i:usize)->Rect {Self::desktop_file(self.slots[i] as usize)}
    pub fn nearest_slot(x:i32,y:i32)->usize {
        (((x-132)/104).clamp(0,3)*5+((y-24)/104).clamp(0,4)) as usize
    }
    pub fn arrange(&mut self,i:usize,slot:usize) {
        if i>=self.file_count||slot>=20{return;}
        let old=self.slots[i];
        if let Some(other)=(0..self.file_count).find(|&j|self.slots[j] as usize==slot){self.slots[other]=old;}
        self.slots[i]=slot as u8;self.selected=Some(i);self.layout_dirty=true;
    }
    pub fn select_file(&mut self,i:usize) {
        self.nav_anchor=None;
        let ctrl=self.modifiers&(1<<17)!=0;let shift=self.modifiers&(1<<16)!=0;
        self.toggle=None;
        if shift {let anchor=self.selected.unwrap_or(i);let lo=self.slots[anchor].min(self.slots[i]);let hi=self.slots[anchor].max(self.slots[i]);
            if !ctrl {self.selection=0;}for j in 0..self.file_count {if (lo..=hi).contains(&self.slots[j]) {self.selection|=1<<j;}}
        }else if ctrl {if self.selection&(1<<i)!=0 {self.toggle=Some(i);}else{self.selection|=1<<i;}self.selected=Some(i);}
        else {if self.selection&(1<<i)==0 {self.selection=1<<i;}self.selected=Some(i);}
    }
    pub fn arrange_group(&mut self,anchor:usize,slot:usize) {
        let mask=self.selection;if mask.count_ones()<=1 {self.arrange(anchor,slot);return;}
        let mut min_x=3;let mut max_x=0;let mut min_y=4;let mut max_y=0;
        for i in 0..self.file_count {if mask&(1<<i)!=0 {let x=self.slots[i] as i32/5;let y=self.slots[i] as i32%5;min_x=min_x.min(x);max_x=max_x.max(x);min_y=min_y.min(y);max_y=max_y.max(y);}}
        let dx=(slot as i32/5-self.slots[anchor] as i32/5).clamp(-min_x,3-max_x);
        let dy=(slot as i32%5-self.slots[anchor] as i32%5).clamp(-min_y,4-max_y);
        let mut old=[false;20];let mut target=[false;20];let mut next=self.slots;
        for i in 0..self.file_count {if mask&(1<<i)!=0 {old[self.slots[i] as usize]=true;next[i]=(self.slots[i] as i32+dx*5+dy) as u8;target[next[i] as usize]=true;}}
        for i in 0..self.file_count {if mask&(1<<i)==0&&target[self.slots[i] as usize] {let free=(0..20).find(|&s|old[s]&&!target[s]).unwrap();next[i]=free as u8;old[free]=false;}}
        self.slots=next;self.layout_dirty=true;
    }
    pub fn update_files(&mut self,files:[DesktopEntry;20],count:usize) {
        let mut slots=[255u8;20];let mut used=[false;20];
        for i in 0..count {if let Some(old)=(0..self.file_count).find(|&j|self.files[j]==files[i]) {let slot=self.slots[old] as usize;slots[i]=slot as u8;used[slot]=true;}}
        for i in 0..count {if slots[i]==255 {let slot=used.iter().position(|&v|!v).unwrap();slots[i]=slot as u8;used[slot]=true;}}
        self.files=files;self.file_count=count;self.slots=slots;self.selected=None;self.selection=0;self.nav_anchor=None;
    }
    pub fn encode_layout(&self,out:&mut [u8;305])->usize {
        out.fill(0);out[..4].copy_from_slice(b"XDL1");out[4]=self.file_count as u8;
        for i in 0..self.file_count {let at=5+i*15;let e=self.files[i];out[at..at+12].copy_from_slice(&e.name);out[at+12]=e.length as u8;out[at+13]=e.folder as u8;out[at+14]=self.slots[i];}
        5+self.file_count*15
    }
    pub fn apply_layout(&mut self,data:&[u8])->bool {
        if data.len()<5||&data[..4]!=b"XDL1" {return false;}
        let count=data[4] as usize;if count>20||data.len()!=5+count*15{return false;}
        let mut records=[DesktopEntry::EMPTY;20];let mut saved=[0u8;20];let mut seen=[false;20];
        for i in 0..count {let at=5+i*15;let n=data[at+12] as usize;let slot=data[at+14] as usize;
            if !(1..=12).contains(&n)||data[at+13]>1||slot>=20||seen[slot]||!data[at..at+n].iter().all(|b|b.is_ascii_graphic()&&!b"/\\:".contains(b))||data[at+n..at+12].iter().any(|&b|b!=0){return false;}
            let mut name=[0;12];name.copy_from_slice(&data[at..at+12]);let entry=DesktopEntry{name,length:n,folder:data[at+13]!=0};
            if records[..i].iter().any(|e|e.name==entry.name){return false;}records[i]=entry;saved[i]=slot as u8;seen[slot]=true;
        }
        let mut slots=[255u8;20];let mut used=[false;20];
        for i in 0..self.file_count {if let Some(j)=records[..count].iter().position(|e|*e==self.files[i]){slots[i]=saved[j];used[saved[j] as usize]=true;}}
        for i in 0..self.file_count {if slots[i]==255 {let j=used.iter().position(|v|!*v).unwrap();slots[i]=j as u8;used[j]=true;}}
        self.slots=slots;true
    }
    pub fn menu(&self)->Rect {Rect{x:12,y:taskbar_y()-464,w:480,h:464}}
    pub fn card(&self,slot:usize)->Rect {let r=self.menu();Rect{x:r.x+16+(slot%2) as i32*218,y:r.y+88+(slot/2) as i32*44,w:212,h:40}}
    pub fn find(&self,name:&[u8])->Option<usize> {self.catalog.entries[..self.catalog.len].iter().position(|e|e.label[..e.label_len].eq_ignore_ascii_case(name))}
    pub fn linked_app(&self, label: [u8; 8]) -> Option<usize> {
        self.catalog.entries[..self.catalog.len].iter().position(|e| e.label == label)
    }
    pub fn shortcut_drop(&self) -> bool {
        self.background && Self::work_area().contains(self.x,self.y)
            && !self.menu().contains(self.x,self.y) && !Self::root().contains(self.x,self.y)
    }
    pub fn apps_key(code: u32) -> bool {
        code as u16 == SUPER_KEY || (code as u16 == 27 && code & ((1<<17)|(1<<18)) == 1<<17)
    }
    pub fn filtered(&self)->([usize;crate::app_catalog::MAX_APPS],usize) {
        let mut out=[0;crate::app_catalog::MAX_APPS];let mut n=0;
        for (i,e) in self.catalog.entries[..self.catalog.len].iter().enumerate() {
            let query=&self.query[..self.query_len];
            let has=|text:&[u8]|query.is_empty()||text.windows(query.len()).any(|w|w.eq_ignore_ascii_case(query));
            if has(&e.label[..e.label_len])||has(e.title()) {out[n]=i;n+=1;}
        }
        (out,n)
    }
    pub fn catalog_changed(&mut self) {self.app_row=0;self.capture=None;self.app_drag=None;let (items,n)=self.filtered();self.menu_selection=if n>0 {Some(items[0])}else{None};}
    fn show_apps(&mut self) {self.power=None;self.context=None;self.open=!self.open;self.sound_open=false;self.capture=None;self.query_len=0;self.catalog_changed();}
    pub fn context_rect(&self)->Option<Rect> {self.context.map(|(x,y,_)|Rect{x,y,w:176,h:if self.context.unwrap().2.is_some(){150}else{210}})}
    fn terminal_action(&mut self) -> Option<Action> {
        if let Some(i) = self.find(b"TERMINAL") { Some(Action::Launch(i)) }
        else { self.show_apps(); self.status(b"Terminal is unavailable on this disk."); None }
    }
    fn context_action(&mut self, row: usize) -> Option<Action> {
        let (_, _, item) = self.context.take()?;
        self.context_row = None;
        if item.is_none() {
            return match row {
                0 => self.terminal_action(),
                1 => { self.show_apps(); None }
                2 => Some(Action::ShowDesktop),
                3 => Some(Action::OpenDesktop(20)),
                4 => Some(Action::FileAction(2)),
                5 => Some(Action::OpenDesktop(21)),
                _ => { self.pointer_focus = !self.pointer_focus; None }
            };
        }
        Some(match row {
            0 => Action::OpenDesktop(item.unwrap_or(20)),
            1 => Action::OpenDesktop(21),
            2 => Action::FileAction(0),
            3 => Action::FileAction(1),
            _ => Action::FileAction(3),
        })
    }
    pub fn visible_apps(&self, count: usize) -> core::ops::Range<usize> {
        let start = (self.app_row * 2).min(count);
        start..(start + APP_ROWS * 2).min(count)
    }
    fn max_app_row(count: usize) -> usize { count.div_ceil(2).saturating_sub(APP_ROWS) }
    pub fn scrollbar(&self, count: usize) -> Option<(Rect, Rect)> {
        let max = Self::max_app_row(count);
        if max == 0 { return None; }
        let r = self.menu();
        let track = Rect { x: r.x + 452, y: r.y + 88, w: 12, h: 348 };
        let height = track.h * APP_ROWS as i32 / (max + APP_ROWS) as i32;
        let thumb = Rect { y: track.y + (track.h - height) * self.app_row as i32 / max as i32,
            h: height, ..track };
        Some((track, thumb))
    }
    pub fn scroll_apps(&mut self, rows: i32) -> bool {
        if !self.open || self.power.is_some() || self.app_drag.is_some() || self.capture.is_some() { return false; }
        let row = self.app_row.saturating_add_signed(rows as isize).min(Self::max_app_row(self.filtered().1));
        if row == self.app_row { return false; }
        self.app_row = row;
        self.menu_selection = None;
        true
    }
    fn drag_scrollbar(&mut self, y: i32) {
        let count = self.filtered().1;
        if let Some((track, thumb)) = self.scrollbar(count) {
            let travel = track.h - thumb.h;
            let offset = (y - track.y - self.app_scroll_grab).clamp(0, travel);
            self.app_row = ((offset * Self::max_app_row(count) as i32 + travel / 2) / travel) as usize;
        }
    }
    pub fn power_button(&self,hit:Hit)->Rect {let r=self.menu();match hit {Hit::Shutdown=>Rect{x:r.x+240,y:r.y+12,w:104,h:28},Hit::Restart=>Rect{x:r.x+352,y:r.y+12,w:112,h:28},Hit::PowerConfirm=>Rect{x:r.x+48,y:r.y+282,w:160,h:28},_=>Rect{x:r.x+256,y:r.y+282,w:160,h:28}}}
    pub fn eject_button(&self) -> Rect {
        let r = self.menu();
        Rect { x: r.x + 136, y: r.y + 12, w: 96, h: 28 }
    }
    pub fn hit(&self)->Option<Hit> {
        if self.open&&self.power.is_some(){for h in [Hit::PowerConfirm,Hit::PowerCancel]{if self.power_button(h).contains(self.x,self.y){return Some(h);}}return None;}
        if let Some(r)=self.context_rect() {if r.contains(self.x,self.y){return Some(Hit::DesktopMenu(((self.y-r.y)/30) as usize));}return None;}

        if Self::apps().contains(self.x,self.y) {return Some(Hit::Apps);}
        if self.open {
            if self.usb_mounted && self.eject_button().contains(self.x, self.y) { return Some(Hit::EjectUsb); }
            for h in [Hit::Shutdown,Hit::Restart]{if self.power_button(h).contains(self.x,self.y){return Some(h);}}
            let (items,n)=self.filtered();
            if self.scrollbar(n).is_some_and(|(track, _)| track.contains(self.x, self.y)) {
                return Some(Hit::AppScroll);
            }
            for (slot,&index) in items[self.visible_apps(n)].iter().enumerate() {if self.card(slot).contains(self.x,self.y) {return Some(Hit::App(index));}}
            return None;
        }
        if Self::sound().contains(self.x,self.y) {return Some(Hit::Sound);}
        if self.sound_open {
            for hit in [Hit::Less,Hit::More,Hit::Mute] {if Self::volume_button(hit).contains(self.x,self.y) {return Some(hit);}}
            return None;
        }
        if Self::terminal().contains(self.x,self.y) {return Some(Hit::Terminal);}
        if Self::exit().contains(self.x,self.y) {return Some(Hit::Exit);}
        for i in 0..DESKS {if Self::pager(i).contains(self.x,self.y) {return Some(Hit::Desk(i));}}
        for i in 0..TASKS {if self.tasks[i].is_some()&&self.task(i).contains(self.x,self.y) {return Some(Hit::Task(i));}}
        if self.background&&Self::root().contains(self.x,self.y) {return Some(Hit::Root);}
        if self.background {for i in 0..self.file_count {if self.file_rect(i).contains(self.x,self.y) {return Some(Hit::Desktop(i));}}}
        None
    }
    pub fn dismiss(&mut self) { self.reset(self.buttons); }
    pub fn reset(&mut self,buttons:u8) {self.toggle=None;self.power=None;self.context=None;self.open=false;self.sound_open=false;self.capture=None;self.app_drag=None;self.menu_selection=None;self.buttons=buttons;self.blocked=false;}
    pub fn next_task(&self,reverse:bool)->Option<u32> {
        let current=self.tasks.iter().position(|t|t.is_some_and(|t|Some(t.pid)==self.focused));let start=current.unwrap_or(if reverse {0}else{TASKS-1});
        for offset in 1..=TASKS {let i=if reverse {(start+TASKS-offset)%TASKS}else{(start+offset)%TASKS};if self.task_desks[i]==self.desk {if let Some(t)=self.tasks[i] {return Some(t.pid);}}}None
    }
    pub fn key(&mut self,code:u32)->(bool,Option<Action>) {
        let key=code as u16;
        if Self::apps_key(code) {self.show_apps();return (true,None);}
        if self.app_drag.is_some() {
            if key==27 {self.reset(self.buttons);}
            return (true,None);
        }
        if code & (3<<17) == 3<<17 && matches!(key, 0x102|0x103) && self.power.is_none() {
            let delta = if key == 0x102 { DESKS-1 } else { 1 };
            return (true, Some(Action::Desk((self.desk+delta)%DESKS, code & (1<<16)!=0)));
        }
        if let Some(rect) = self.context_rect() {
            let count = (rect.h / 30) as usize;
            match key {
                27 => { self.context=None; self.context_row=None; self.capture=None; }
                0x100 => self.context_row = Some(self.context_row.map_or(count - 1, |i| (i + count - 1) % count)),
                0x101 => self.context_row = Some(self.context_row.map_or(0, |i| (i + 1) % count)),
                0x104 => self.context_row = Some(0),
                0x105 => self.context_row = Some(count - 1),
                10 => return (true, self.context_row.and_then(|row| self.context_action(row))),
                _ => (),
            }
            return (true,None);
        }
        if self.sound_open&&key==27 {self.reset(self.buttons);return (true,None);}
        if !self.open {
            if !self.keyboard {return (false,None);}
            if key==27 {if self.selection==0&&self.selected.is_none(){return (false,None);}self.selection=0;self.selected=None;self.nav_anchor=None;return (true,None);}
            if key==0x106 {return (true,Some(Action::FileAction(3)));}
            if code&(1<<17)!=0 {match key {67|99=>return (true,Some(Action::FileAction(0))),88|120=>return (true,Some(Action::FileAction(1))),86|118=>return (true,Some(Action::FileAction(2))),_=>()}}
            if matches!(key,65|97)&&code&(1<<17)!=0 {self.selection=(1u32<<self.file_count)-1;self.selected=self.selected.or_else(||if self.file_count>0 {Some(0)}else{None});return (true,None);}
            if key==10 {return (true,self.selected.filter(|&i|self.selection==1<<i).map(Action::OpenDesktop));}
            if key==32 {if let Some(i)=self.selected {self.selection^=1<<i;}return (true,None);}
            if (0x100..=0x105).contains(&key)&&self.file_count>0 {
                let current=self.selected.unwrap_or_else(||(0..self.file_count).min_by_key(|&i|self.slots[i]).unwrap());
                let at=self.slots[current] as i32;let x=at/5;let y=at%5;
                let next=if key==0x104 {(0..self.file_count).min_by_key(|&i|self.slots[i]).unwrap()}else if key==0x105 {(0..self.file_count).max_by_key(|&i|self.slots[i]).unwrap()}else if self.selected.is_none(){current}else{
                    (0..self.file_count).filter_map(|i|{let dx=self.slots[i] as i32/5-x;let dy=self.slots[i] as i32%5-y;
                        let (forward,side)=match key {0x100=>(-dy,dx.abs()),0x101=>(dy,dx.abs()),0x102=>(-dx,dy.abs()),_=>(dx,dy.abs())};
                        if forward>0 {Some((side*100+forward,i))}else{None}
                    }).min().map_or(current,|(_,i)|i)
                };
                if code&(1<<16)!=0 {let anchor=*self.nav_anchor.get_or_insert(current);let lo=self.slots[anchor].min(self.slots[next]);let hi=self.slots[anchor].max(self.slots[next]);if code&(1<<17)==0 {self.selection=0;}for i in 0..self.file_count {if (lo..=hi).contains(&self.slots[i]){self.selection|=1<<i;}}}
                else {self.nav_anchor=None;if code&(1<<17)==0 {self.selection=1<<next;}}
                self.selected=Some(next);return (true,None);
            }
            return (false,None);
        }
        if let Some(restart)=self.power {
            match key {
                9 | 0x102 | 0x103 => self.power_confirm_focus = !self.power_confirm_focus,
                89 | 121 => {self.power=None;return(true,Some(Action::Power(restart)));},
                10 if self.power_confirm_focus => {self.power=None;return(true,Some(Action::Power(restart)));},
                10 | 27 | 78 | 110 => self.power=None,
                _ => (),
            }
            return(true,None);
        }
        let (items,n)=self.filtered();
        match key {
            0x107 | 0x108 => {
                self.scroll_apps(if key == 0x107 { -(APP_ROWS as i32) } else { APP_ROWS as i32 });
                self.menu_selection = items.get(self.app_row * 2).copied().filter(|_| n > 0);
            }
            27=>{self.open=false;self.menu_selection=None;self.capture=None;},
            0x100..=0x105 if n>0=>{
                let at=self.menu_selection.and_then(|i|items[..n].iter().position(|v|*v==i));
                let first = self.app_row * 2;
                let next = match (key, at) {
                    (0x104, _) => 0,
                    (0x105, _) => n - 1,
                    (_, None) => first.min(n - 1),
                    (0x100, Some(i)) => if i >= 2 { i - 2 } else { n - 1 },
                    (0x101, Some(i)) => if i + 2 < n { i + 2 } else { 0 },
                    (0x102, Some(i)) => (i + n - 1) % n,
                    (_, Some(i)) => (i + 1) % n,
                };
                self.menu_selection = Some(items[next]);
                let row = next / 2;
                if row < self.app_row { self.app_row = row; }
                else if row >= self.app_row + APP_ROWS { self.app_row = row + 1 - APP_ROWS; }
            }
            10=>{self.open=false;self.capture=None;return (true,self.menu_selection.take().filter(|i|items[..n].contains(i)).map(Action::Launch));},
            8=>{self.query_len=self.query_len.saturating_sub(1);self.catalog_changed();},
            32..=126 if code&((1<<17)|(1<<18))==0=>{if self.query_len<QUERY {self.query[self.query_len]=key as u8;self.query_len+=1;self.catalog_changed();}}
            _=>(),
        }(true,None)
    }
    pub fn input(&mut self,x:i32,y:i32,buttons:u8,lost:bool)->(bool,Option<Action>,bool) {
        let previous=(self.open,self.sound_open,self.capture,self.hit(),self.menu_selection,self.context,self.selection);
        let previous_drag=self.app_drag;
        if (x,y)!=(self.x,self.y) || buttons != self.buttons || lost { self.context_row = None; }
        if (x,y)!=(self.x,self.y)||buttons!=self.buttons||lost {self.menu_selection=None;}
        self.x=x;self.y=y;let pressed=buttons&!self.buttons;let released=self.buttons&!buttons;self.buttons=buttons;
        let consumed=self.context.is_some()||self.open||self.sound_open||self.capture.is_some()||self.blocked||y>=taskbar_y()||matches!(self.hit(),Some(Hit::Root|Hit::Desktop(_)));
        if lost {self.reset(buttons);return (consumed,None,true);}
        if self.capture == Some(Hit::AppScroll) {
            self.drag_scrollbar(y);
            if released & 1 != 0 { self.capture = None; self.blocked = false; }
            return (true, None, true);
        }
        if pressed & 1 != 0 && self.hit() == Some(Hit::AppScroll) {
            if let Some((_, thumb)) = self.scrollbar(self.filtered().1) {
                self.capture = Some(Hit::AppScroll);
                self.app_scroll_grab = if thumb.contains(x, y) { y - thumb.y } else { thumb.h / 2 };
                self.drag_scrollbar(y);
                return (true, None, true);
            }
        }
        if pressed&2!=0&&y<taskbar_y()&&self.background&&!self.open&&!self.sound_open {
            let item=match self.hit(){Some(Hit::Desktop(i))=>Some(i),_=>None};
            self.context=Some((x.clamp(0,crate::display_layout::width()-176),y.clamp(0,taskbar_y()-if item.is_some(){150}else{210}),item));self.capture=None;self.selected=item;if let Some(i)=item {if self.selection&(1<<i)==0 {self.selection=1<<i;}}else{self.selection=0;}return (true,None,true);
        }
        if pressed&1!=0&&self.context.is_some()&&self.hit().is_none() {self.context=None;self.capture=None;self.blocked=true;return (true,None,true);}
        if pressed&1!=0 {self.gesture_modifiers=self.modifiers;self.press=(x,y);self.blocked=consumed;self.capture=self.hit();if let Some(Hit::Desktop(i))=self.capture {self.select_file(i);}else if self.capture.is_none()&&self.background {self.selection=0;self.selected=None;}if self.capture.is_none() {if self.open&&!self.menu().contains(x,y) {self.open=false;}if self.sound_open&&!Self::sound_panel().contains(x,y) {self.sound_open=false;}}}
        let mut action=None;
        if let Some(Hit::App(index))=self.capture {
            if (x-self.press.0).abs().max((y-self.press.1).abs())>=6 {
                self.app_drag=Some(index);
            }
        }
        if released&1!=0 {
            if let Some(index)=self.app_drag.take() {
                if self.shortcut_drop() {
                    self.open=false;
                    action=Some(Action::CreateShortcut(index,Self::nearest_slot(x,y)));
                }
                self.capture=None;
                self.blocked=false;
                return (true,action,true);
            }
            if let Some(hit)=self.capture {if Some(hit)==self.hit() {match hit {
                Hit::EjectUsb=>action=Some(Action::EjectUsb),
                Hit::Shutdown | Hit::Restart => { self.power=Some(hit == Hit::Restart); self.power_confirm_focus=false; },
                Hit::PowerCancel=>self.power=None,Hit::PowerConfirm=>{action=self.power.take().map(Action::Power);},
                Hit::Apps=>self.show_apps(),Hit::App(i)=>{self.open=false;action=Some(Action::Launch(i));},
                Hit::Terminal=>action=self.terminal_action(),
                Hit::Root=>action=Some(Action::OpenRoot),
                Hit::DesktopMenu(row)=>{action=self.context_action(row);},
                Hit::AppScroll => (),
                Hit::Desktop(i)=>{if let Some(j)=self.toggle.take(){self.selection^=1<<j;}if self.gesture_modifiers&((1<<16)|(1<<17))==0&&self.selection.count_ones()==1 {action=Some(Action::OpenDesktop(i));}},
                Hit::Desk(i)=>action=Some(Action::Desk(i,self.gesture_modifiers & (1<<16)!=0)),
                Hit::Task(i)=>action=self.tasks[i].map(|t|Action::Focus(t.pid)),Hit::Exit=>action=Some(Action::Exit),
                Hit::Sound=>{self.sound_open=!self.sound_open;self.open=false;},
                Hit::Less=>{self.volume=self.volume.saturating_sub(10);action=Some(Action::Volume(self.volume));},
                Hit::More=>{self.volume=(self.volume+10).min(100);action=Some(Action::Volume(self.volume));},
                Hit::Mute=>{self.volume=if self.volume==0 {60}else{0};action=Some(Action::Volume(self.volume));},
            }}}self.capture=None;self.blocked=false;
        }(consumed,action,previous_drag.is_some()||self.app_drag.is_some()||previous!=(self.open,self.sound_open,self.capture,self.hit(),self.menu_selection,self.context,self.selection))
    }
}
