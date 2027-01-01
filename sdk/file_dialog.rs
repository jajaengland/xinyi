//! Reusable file picker. Browsing never changes the application's working directory.
use super::{
    directory::{self, Listing},
    gui, key,
    widgets::{Button, Rect, Scrollbar, TextInput},
    window::{self, Draw},
};
pub enum Result {
    Pending,
    Cancel,
    Accept {
        path: [u8; 105],
        len: usize,
        volume: u32,
    },
}
pub struct Dialog {
    pub save: bool,
    path: [u8; 105],
    len: usize,
    volume: u32,
    list: Listing,
    drives: Listing,
    show_drives: bool,
    offset: u16,
    selected: Option<usize>,
    pub input: TextInput<105>,
    bar: Scrollbar,
    buttons: [Button; 4],
    focus: u8,
    last: Option<usize>,
    clicked: u32,
    mouse: u32,
    message: &'static [u8],
}
const FIELD: Rect = Rect::new(120, 288, 440, 28);
impl Dialog {
    pub fn new(save: bool) -> Self {
        let mut path = [0; 105];
        let n = super::working_directory(&mut path);
        let len = if n > 0 {
            n as usize
        } else {
            path[0] = b'/';
            1
        };
        let mut d = Self {
            save,
            path,
            len,
            volume: directory::volume(),
            list: Listing::new(),
            drives: Listing::new(),
            show_drives: false,
            offset: 0,
            selected: None,
            input: TextInput::new(),
            bar: Scrollbar::new(Rect::new(560, 108, 16, 160)),
            buttons: [
                Button::new(Rect::new(64, 76, 48, 24)),
                Button::new(Rect::new(352, 324, 96, 24)),
                Button::new(Rect::new(464, 324, 96, 24)),
                Button::new(Rect::new(480, 76, 80, 24)),
            ],
            focus: 0,
            last: None,
            clicked: 0,
            mouse: 0,
            message: b"Enter a name or choose a file. Tab changes focus.",
        };
        d.read_drives();
        d.refresh();
        d
    }
    fn refresh(&mut self) {
        if self.volume != directory::volume() {
            self.list = Listing::new();
            self.offset = 0;
            self.bar.range(0, 10);
            self.bar.value = 0;
            self.message = gui::report(2,b"Drive changed. Cancel and reopen this dialog.");
            return;
        }
        let n = if self.show_drives {
            self.list = Listing::new();
            self.list.total = self.drives.count + 1;
            self.list.count = self.list.total.saturating_sub(u32::from(self.offset)).min(10);
            0
        } else {
            directory::list_folder(&self.path[..self.len], self.offset, &mut self.list)
        };
        if n < 0 {
            self.list = Listing::new();
            self.message = gui::report(2,b"Cannot read this folder.");
        }
        let max = self.list.total.saturating_sub(10).min(u32::from(u16::MAX));
        if self.offset as u32 > max {
            self.offset = max as u16;
            self.refresh();
            return;
        }
        self.bar.range(self.list.total.saturating_sub(10), 10);
        self.bar.value = self.offset as u32;
        self.selected = None;
        self.last = None;
    }
    fn read_drives(&mut self) {
        if directory::list_volumes(&mut self.drives) < 0 {
            self.drives = Listing::new();
        }
        self.drives.count = self.drives.count.min(u32::from(b'Z' - b'A'));
    }
    fn drive_location(&self, path: &[u8]) -> (usize, u8) {
        let Some(prefix) = path.get(..9).filter(|p| p.eq_ignore_ascii_case(b"/VOLUMES/")) else {
            return (1, b'A');
        };
        let name = path[prefix.len()..].split(|&b| b == b'/').next().unwrap_or_default();
        self.drives.entries[..self.drives.count as usize].iter()
            .position(|entry| entry.name[..entry.length as usize].eq_ignore_ascii_case(name))
            .map_or((1, b'A'), |index|
                (prefix.len() + name.len(), self.drives.entries[index].drive_letter(b'B' + index as u8)))
    }
    fn toggle_drives(&mut self) {
        self.show_drives = !self.show_drives;
        if self.show_drives { self.read_drives(); }
        self.focus = if self.show_drives { 1 } else { 0 };
        self.offset = 0;
        self.refresh();
        if self.show_drives && self.list.count != 0 { self.selected = Some(0); }
    }
    fn open_drive(&mut self, row: usize) {
        let mut path = [0; 105];
        path[0] = b'/';
        let index = self.offset as usize + row;
        let mut len = 1;
        if index != 0 {
            let entry = self.drives.entries[index - 1];
            let name = &entry.name[..entry.length as usize];
            path[..9].copy_from_slice(b"/VOLUMES/");
            path[9..9 + name.len()].copy_from_slice(name);
            len = 9 + name.len();
        }
        if self.open_folder(path, len) { self.focus = 0; }
    }
    fn open_folder(&mut self, path: [u8; 105], len: usize) -> bool {
        let mut listing = Listing::new();
        if directory::list_folder(&path[..len], 0, &mut listing) < 0 {
            self.message = gui::report(2,b"Cannot open this folder.");
            return false;
        }
        self.set_folder(path, len);
        true
    }
    fn set_folder(&mut self, path: [u8; 105], len: usize) {
        self.path = path;
        self.len = len;
        self.show_drives = false;
        self.offset = 0;
        if !self.save { self.input.set(b""); }
        self.refresh();
    }
    fn change_folder(&mut self, name: &[u8]) {
        let (mut p, mut n) = (self.path, self.len);
        if name == b".." {
            if self.show_drives || n <= self.drive_location(&p[..n]).0 { return; }
            n = p[..n].iter().rposition(|&b| b == b'/').unwrap_or(0).max(1);
        } else {
            if n > 1 {
                if n == 105 {
                    return;
                }
                p[n] = b'/';
                n += 1;
            }
            if name.len() > 105 - n {
                self.message = gui::report(2,b"Path is too deep.");
                return;
            }
            p[n..n + name.len()].copy_from_slice(name);
            n += name.len();
        }
        self.open_folder(p, n);
    }
    fn choose(&mut self, row: usize) {
        self.selected = Some(row);
        if self.show_drives { return; }
        let e = self.list.entries[row];
        if e.flags & 1 == 0 {
            self.input.set(&e.name[..e.length as usize]);
        }
    }
    fn activate(&mut self) -> Result {
        if self.volume != directory::volume() || (self.volume as i32) < 0 {
            self.message = gui::report(2,b"Drive changed or unavailable. Cancel and reopen.");
            return Result::Pending;
        }
        if self.show_drives {
            if let Some(row) = self.selected { self.open_drive(row); }
            return Result::Pending;
        }
        if self.input.len == 0 {
            if let Some(row) = self.selected {
                let e = self.list.entries[row];
                if e.flags & 1 != 0 {
                    self.change_folder(&e.name[..e.length as usize]);
                    return Result::Pending;
                }
            }
            self.message = gui::report(2,b"Enter a filename first.");
            return Result::Pending;
        }
        let mut path = [0; 105];
        let text = &self.input.bytes[..self.input.len];
        let prefix = if matches!(text[0], b'/' | b'\\') {
            0
        } else {
            self.len + usize::from(self.len > 1)
        };
        if prefix + text.len() > 105 {
            self.message = gui::report(2,b"Path is too long.");
            return Result::Pending;
        }
        if prefix != 0 {
            path[..self.len].copy_from_slice(&self.path[..self.len]);
            if self.len > 1 {
                path[self.len] = b'/';
            }
        }
        path[prefix..prefix + text.len()].copy_from_slice(text);
        let len = prefix + text.len();
        let mut listing = Listing::new();
        if directory::list_folder(&path[..len], 0, &mut listing) == 0 {
            self.input.set(b"");
            self.set_folder(path, len);
            return Result::Pending;
        }
        if self.save && self.drive_location(&path[..len]).1 != b'A' {
            self.message = gui::report(1, b"This drive is read-only. Choose a writable folder.");
            return Result::Pending;
        }
        Result::Accept {
            path,
            len,
            volume: self.volume,
        }
    }
    pub fn pointer_feedback(&self)->u32 {self.buttons.iter().fold(0,|state,b|(state<<2)|u32::from(b.hover)|(u32::from(b.pressed&&b.hover)<<1))}
    pub fn reset(&mut self, buttons: u32) {
        self.mouse = buttons;
        self.bar.reset(buttons);
        for b in &mut self.buttons {
            b.reset(buttons);
        }
        self.last = None;
    }
    pub fn event(&mut self, e: window::Event) -> Result {
        match e.kind {
            window::SCROLL=>{self.offset=(self.offset as i32+(e.code as i32).clamp(-8,8)*3).clamp(0,self.bar.max as i32) as u16;self.refresh();},
            window::RESET => self.reset(e.buttons),
            window::VOLUMES_CHANGED => {
                self.read_drives();
                if e.code == 0 && directory::is_usb_path(&self.path[..self.len])
                    && self.drive_location(&self.path[..self.len]).0 == 1
                {
                    self.path[0] = b'/';
                    self.len = 1;
                    if !self.save { self.input.set(b""); }
                }
                self.offset = 0;
                self.refresh();
            }
            window::KEY => {
                let code = e.code as u16;
                match code {
                    68 | 100 if e.code & key::ALT != 0 => self.toggle_drives(),
                    27 => return Result::Cancel,
                    9 => {
                        if let Some(next) = gui::tab_focus(Some(self.focus), &[0, 1, 2, 3, 4, 5], e.code & key::SHIFT != 0) {
                            self.focus = next;
                        }
                    }
                    10 => {
                        if self.focus == 5 { self.toggle_drives(); return Result::Pending; }
                        if self.focus == 3 {
                            return Result::Cancel;
                        }
                        if self.focus == 4 {
                            self.change_folder(b"..");
                        } else if self.show_drives {
                            return self.activate();
                        } else if self.focus == 1 {
                            if let Some(row) = self.selected {
                                let entry = self.list.entries[row];
                                if entry.flags & 1 != 0 {
                                    self.change_folder(&entry.name[..entry.length as usize]);
                                } else {
                                    return self.activate();
                                }
                            }
                        } else {
                            return self.activate();
                        }
                    }
                    key::UP if e.code & key::ALT != 0 => self.change_folder(b".."),
                    key::PAGE_UP | key::PAGE_DOWN => {
                        self.offset = if code == key::PAGE_UP {
                            self.offset.saturating_sub(10)
                        } else {
                            (self.offset as u32 + 10).min(self.bar.max) as u16
                        };
                        self.refresh();
                    }
                    key::UP | key::DOWN if self.focus == 1 => {
                        let total = self.list.count.min(10) as usize;
                        if total > 0 {
                            let next = self.selected.map_or(0, |i| if code == key::UP {
                                i.saturating_sub(1)
                            } else {
                                (i + 1).min(total - 1)
                            });
                            self.choose(next);
                        }
                    }
                    _ if self.focus == 0 => {
                        gui::edit_key(&mut self.input, e.code);
                    }
                    _ => (),
                }
            }
            window::POINTER => {
                let down = e.buttons & 1 != 0 && self.mouse & 1 == 0;
                let dragging = self.bar.dragging();
                if self.bar.pointer(e.x, e.y, e.buttons) {
                    self.offset = self.bar.value as u16;
                    self.refresh();
                }
                let mut clicked = None;
                for (i, b) in self.buttons.iter_mut().enumerate() {
                    if b.pointer(e.x, e.y, e.buttons) {
                        clicked = Some(i);
                    }
                }
                if let Some(i) = clicked {
                    match i {
                        0 => self.change_folder(b".."),
                        1 => return self.activate(),
                        2 => return Result::Cancel,
                        _ => { self.toggle_drives(); self.mouse = e.buttons; return Result::Pending; }
                    }
                }
                if down && !dragging {
                    if FIELD.contains(e.x, e.y) {
                        self.focus = 0;
                        let cols = ((FIELD.w - 12) / 8) as usize;
                        let start = self.input.cursor.saturating_sub(cols - 1);
                        self.input.cursor =
                            (start + ((e.x - FIELD.x - 6).max(0) / 8) as usize).min(self.input.len);
                        self.input.anchor = None;
                    } else if Rect::new(64, 108, 496, 160).contains(e.x, e.y) {
                        self.focus = 1;
                        let row = ((e.y - 108) / 16) as usize;
                        if row < (self.list.count as usize).min(10) {
                            self.choose(row);
                            let now = super::ticks();
                            if self.last == Some(row) && now.wrapping_sub(self.clicked) < 30 {
                                let entry = self.list.entries[row];
                                self.last = None;
                                if self.show_drives {
                                    self.open_drive(row);
                                    self.mouse = e.buttons;
                                    return Result::Pending;
                                }
                                if entry.flags & 1 != 0 {
                                    self.change_folder(&entry.name[..entry.length as usize]);
                                } else {
                                    return self.activate();
                                }
                            } else {
                                self.last = Some(row);
                                self.clicked = now;
                            }
                        } else {
                            self.selected = None;
                            self.last = None;
                        }
                    } else {
                        for (i, b) in self.buttons.iter().enumerate() {
                            if b.rect.contains(e.x, e.y) {
                                self.focus = [4, 2, 3, 5][i];
                            }
                        }
                    }
                }
                self.mouse = e.buttons;
            }
            _ => (),
        }
        Result::Pending
    }
    pub fn paint(&self, w: u32) {
        gui::dialog_flat(
            w,
            if self.save { b"Save as" } else { b"Open file" },
            Rect::new(48, 40, 544, 316),
        );
        gui::button_flat_focus(w,&self.buttons[0],b"Up",false,self.focus==4);
        gui::button_flat_focus(w, &self.buttons[3], if self.show_drives { b"Back" } else { b"Drives" }, false, self.focus == 5);
        let (root,letter) = self.drive_location(&self.path[..self.len]);
        let mut address = [0; 107];
        address[..3].copy_from_slice(&[letter,b':',b'\\']);
        let tail = self.path.get(root + usize::from(root > 1)..self.len).unwrap_or_default();
        for (out, &byte) in address[3..].iter_mut().zip(tail) {
            *out = if byte == b'/' { b'\\' } else { byte };
        }
        let end = 3 + tail.len();
        window::draw(
            w,
            &[
                Draw::text(120, 80, 0, if self.show_drives { b"Select a drive" } else { &address[end.saturating_sub(44)..end] }),
                Draw::rect(64, 108, 496, 160, 0xffffff),
            ],
        );
        for (i, e) in self.list.entries[..(self.list.count as usize).min(10)]
            .iter()
            .enumerate()
        {
            let y = 108 + i as u32 * 16;
            let selected = self.selected == Some(i);
            if selected {
                window::draw(w, &[Draw::rect(64, y, 496, 16, 0x153e8e)]);
            }
            if self.show_drives {
                let index = self.offset as usize + i;
                let drive = if index == 0 { b'A' } else {
                    self.drives.entries[index - 1].drive_letter(b'A' + index as u8)
                };
                let letter = [drive, b':'];
                let name = if index == 0 { b"System" as &[u8] } else {
                    let entry = &self.drives.entries[index - 1];
                    &entry.name[..entry.length as usize]
                };
                let ink = if selected { 0xffffff } else { 0 };
                window::draw(w, &[Draw::text(72,y,ink,&letter), Draw::text(104,y,ink,name),
                    Draw::text(440,y,ink,if index == 0 { b"System drive" } else { b"Read-only" })]);
                continue;
            }
            window::draw(
                w,
                &[
                    Draw::text(
                        72,
                        y,
                        if selected { 0xffffff } else { 0 },
                        &e.name[..e.length as usize],
                    ),
                    Draw::text(
                        480,
                        y,
                        if selected { 0xffffff } else { 0 },
                        if e.flags & 1 != 0 { b"Folder" } else { b"File" },
                    ),
                ],
            );
        }
        gui::scrollbar_flat(w,&self.bar);
        window::draw(
            w,
            &[
                Draw::text(64, 272, 0, &self.message[..self.message.len().min(64)]),
                Draw::text(64, 294, 0, b"Name:"),
            ],
        );
        gui::text_input(w, FIELD, &self.input, self.focus == 0);
        gui::outline(w,FIELD,if self.focus==0 {0x367c85}else {0xc6d3dc});
        gui::button_flat_focus(
            w,
            &self.buttons[1],
            if self.save { b"Save" } else { b"Open" },
            true,self.focus == 2,
        );
        gui::button_flat_focus(w,&self.buttons[2],b"Cancel",false,self.focus==3);
    }
}
