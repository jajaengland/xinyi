
use core::fmt;
use core::fmt::Write;
use core::ptr::{read_volatile, write_volatile};

const VGA_BUFFER: *mut u8 = 0xB8000 as *mut u8;

static mut EFI_CELLS: [u8; WIDTH * HEIGHT * 2] = [0; WIDTH * HEIGHT * 2];

fn buffer() -> *mut u8 {
    if crate::multiboot::efi_handoff().is_some() {
        core::ptr::addr_of_mut!(EFI_CELLS).cast()
    } else { VGA_BUFFER }
}

// Cache the last rendered character, attribute, and cursor state per cell.
static mut EFI_DRAWN: [u32; WIDTH * HEIGHT] = [u32::MAX; WIDTH * HEIGHT];
static mut EFI_REPAINT: bool = true;

pub(crate) fn repaint() {
    unsafe { EFI_REPAINT = true; }
    refresh();
}

fn refresh() {
    if crate::graphics::active() { return; }
    let Some([_, _, base, width, height, pitch, rgb]) = crate::multiboot::efi_handoff() else { return; };
    let (width, height, pitch) = (width as usize, height as usize, pitch as usize);
    if width < 640 || height < 400 { return; }
    let x = (width - 640) / 2;
    let y = (height - 400) / 2;
    let writer = unsafe { &*core::ptr::addr_of!(WRITER) };
    let visible = unsafe { CURSOR_VISIBLE };
    let drawn = unsafe { &mut *core::ptr::addr_of_mut!(EFI_DRAWN) };
    let full = unsafe { core::mem::replace(&mut *core::ptr::addr_of_mut!(EFI_REPAINT), false) };
    if full {
        for row in 0..height {
            for col in 0..width {
                unsafe { write_volatile((base as usize + row*pitch + col*4) as *mut u32, 0); }
            }
        }
    }
    let mut palette = [0,0x0000aa,0x00aa00,0x00aaaa,0xaa0000,0xaa00aa,0xaa5500,0xaaaaaa,
                       0x555555,0x5555ff,0x55ff55,0x55ffff,0xff5555,0xff55ff,0xffff55,0xffffff];
    if rgb == 0 {
        for color in &mut palette {
            *color = (*color & 0xff00) | ((*color & 255) << 16) | ((*color >> 16) & 255);
        }
    }
    let cells = core::ptr::addr_of!(EFI_CELLS).cast::<u8>();
    for (index, previous) in drawn.iter_mut().enumerate() {
        let (col, row) = (index % WIDTH, index / WIDTH);
        let ch = unsafe { cells.add(index * 2).read() };
        let attr = unsafe { cells.add(index * 2 + 1).read() };
        let cursor = visible && writer.row == row && writer.column == col;
        let state = u32::from(ch) | (u32::from(attr) << 8) | (u32::from(cursor) << 16);
        if !full && *previous == state { continue; }
        *previous = state;
        let fg = palette[(attr & 15) as usize];
        let bg = palette[((attr >> 4) & 7) as usize];
        let left = x + col * 8;
        let top = y + row * 16;
        for dy in 0..16 {
            let mask = if cursor && dy >= 14 { 255 } else { crate::ui_font::FONT[ch as usize * 16 + dy] };
            let dest = (base as usize + (top+dy)*pitch + left*4) as *mut u32;
            for dx in 0..8 {
                unsafe { write_volatile(dest.add(dx), if mask & (0x80 >> dx) != 0 { fg } else { bg }); }
            }
        }
    }
}

const VGA_CONTROL: u16 = 0x3D4;
const VGA_DATA: u16 = 0x3D5;

const WIDTH: usize = 80;
const HEIGHT: usize = 25;

const DEFAULT_COLOR: u8 = 0x0A;

pub struct Writer {
    column: usize,
    row: usize,
    color: u8,
    scroll_count: usize,
}

impl Writer {
    pub const fn new() -> Self {
        Self {
            column: 0,
            row: 0,
            color: DEFAULT_COLOR,
            scroll_count: 0,
        }
    }

    fn update_cursor(&self) {
        if crate::multiboot::efi_handoff().is_some() { return; }
        let position = (self.row * WIDTH + self.column) as u16;

        unsafe {
            // Select the VGA cursor's low position byte.
            core::arch::asm!(
                "out dx, al",
                in("dx") VGA_CONTROL,
                in("al") 0x0Fu8,
                options(nomem, nostack, preserves_flags)
            );

            // Write the low position byte.
            core::arch::asm!(
                "out dx, al",
                in("dx") VGA_DATA,
                in("al") position as u8,
                options(nomem, nostack, preserves_flags)
            );

            // Select the VGA cursor's high position byte.
            core::arch::asm!(
                "out dx, al",
                in("dx") VGA_CONTROL,
                in("al") 0x0Eu8,
                options(nomem, nostack, preserves_flags)
            );

            // Write the high position byte.
            core::arch::asm!(
                "out dx, al",
                in("dx") VGA_DATA,
                in("al") (position >> 8) as u8,
                options(nomem, nostack, preserves_flags)
            );
        }
    }

    fn put_cell(&mut self, column: usize, row: usize, character: u8) {
        let offset = (row * WIDTH + column) * 2;

        unsafe {
            write_volatile(buffer().add(offset), character);
            write_volatile(buffer().add(offset + 1), self.color);
        }
    }

    fn clear_row(&mut self, row: usize) {
        for column in 0..WIDTH {
            self.put_cell(column, row, b' ');
        }
    }

    pub fn clear_screen(&mut self) {
        for row in 0..HEIGHT {
            self.clear_row(row);
        }

        self.column = 0;
        self.row = 0;
        self.update_cursor();
    }

    pub fn set_color(&mut self, color: u8) {
        self.color = color;
    }

    fn scroll(&mut self) {
        self.scroll_count = self.scroll_count.wrapping_add(1);
        for row in 1..HEIGHT {
            for column in 0..WIDTH {
                let source = (row * WIDTH + column) * 2;
                let destination = ((row - 1) * WIDTH + column) * 2;

                unsafe {
                    let character =
                        read_volatile(buffer().add(source));
                    let color =
                        read_volatile(buffer().add(source + 1));

                    write_volatile(buffer().add(destination), character);
                    write_volatile(buffer().add(destination + 1), color);
                }
            }
        }

        self.clear_row(HEIGHT - 1);
        self.row = HEIGHT - 1;
    }

    fn new_line(&mut self) {
        self.column = 0;
        self.row += 1;

        if self.row >= HEIGHT {
            self.scroll();
        }
    }

    fn write_byte(&mut self, byte: u8) {
        match byte {

b'\n' => self.new_line(),

            b'\r' => self.column = 0,

            b'\t' => {
                for _ in 0..4 {
                    self.write_byte(b' ');
                }
                return;
            }

            byte => {
                if self.column >= WIDTH {
                    self.new_line();
                }

                self.put_cell(self.column, self.row, byte);
                self.column += 1;

                if self.column >= WIDTH {
                    self.new_line();
                }
            }
        }

        self.update_cursor();
    }

    pub fn backspace(&mut self) {
        if self.column > 0 {
            self.column -= 1;
        } else if self.row > 0 {
            self.row -= 1;
            self.column = WIDTH - 1;
        } else {
            return;
        }

        self.put_cell(self.column, self.row, b' ');
        self.update_cursor();
    }

    // Move the visible hardware cursor without changing screen text.
    pub fn move_cursor(&mut self, column: usize, row: usize) {
        self.column = column.min(WIDTH - 1);
        self.row = row.min(HEIGHT - 1);
        self.update_cursor();
    }
}

impl Write for Writer {
    fn write_str(&mut self, string: &str) -> fmt::Result {
        for byte in string.bytes() {
            self.write_byte(byte);
        }

        Ok(())
    }
}

static mut WRITER: Writer = Writer::new();
static mut CURSOR_VISIBLE: bool = true;

pub fn cursor_visible() -> bool {if let Some(c)=crate::pty::console() {return c.visible;} unsafe { CURSOR_VISIBLE } }
pub fn set_cursor_visible(visible: bool) {
    if let Some(c)=crate::pty::console() {c.visible=visible;c.touch();return;}
    unsafe {
        if crate::multiboot::efi_handoff().is_some() {
            CURSOR_VISIBLE = visible;
            refresh();
            return;
        }
        core::arch::asm!("out dx, al", in("dx") VGA_CONTROL, in("al") 0x0au8, options(nomem, nostack, preserves_flags));
        let mut value: u8;
        core::arch::asm!("in al, dx", in("dx") VGA_DATA, out("al") value, options(nomem, nostack, preserves_flags));
        value = (value & !0x20) | if visible { 0 } else { 0x20 };
        core::arch::asm!("out dx, al", in("dx") VGA_DATA, in("al") value, options(nomem, nostack, preserves_flags));
        CURSOR_VISIBLE = visible;
    }
}

pub fn clear_screen() {
    if let Some(c)=crate::pty::console() {c.clear();return;}
    unsafe {
        let writer = core::ptr::addr_of_mut!(WRITER);
        (*writer).clear_screen();
    }
    refresh();
}

pub fn set_color(color: u8) {
    if let Some(c)=crate::pty::console() {c.color=color;return;}
    unsafe {
        let writer = core::ptr::addr_of_mut!(WRITER);
        (*writer).set_color(color);
    }
}

pub fn color() -> u8 {
    if let Some(c)=crate::pty::console() {return c.color;}
    unsafe { (*core::ptr::addr_of!(WRITER)).color }
}

/// Overwrite cells without changing the cursor, interpreting controls or scrolling.
/// The caller validates the entire span before the first cell is changed.
pub fn draw_text(column: usize, row: usize, color: u8, bytes: &[u8]) {
    assert!(column < WIDTH && row < HEIGHT && bytes.len() <= WIDTH - column);
    if let Some(c)=crate::pty::console() {c.draw(column,row,color,bytes);return;}
    for (index, &byte) in bytes.iter().enumerate() {
        let offset = (row * WIDTH + column + index) * 2;
        let character = if byte < 32 || byte == 127 { b' ' } else { byte };
        unsafe {
            write_volatile(buffer().add(offset), character);
            write_volatile(buffer().add(offset + 1), color);
        }
    }
    refresh();
}

pub fn backspace() {
    if let Some(c)=crate::pty::console() {c.write(&[8]);return;}
    unsafe {
        let writer = core::ptr::addr_of_mut!(WRITER);
        (*writer).backspace();
    }
    refresh();
}

// Move the hardware cursor without erasing or rewriting text.
pub fn move_cursor(column: usize, row: usize) {
    if let Some(c)=crate::pty::console() {c.position(column,row);return;}
    unsafe {
        let writer = core::ptr::addr_of_mut!(WRITER);
        (*writer).move_cursor(column, row);
    }
    refresh();
}

pub fn cursor_position() -> (usize, usize) {
    if let Some(c)=crate::pty::console() {return (c.x,c.y);}
    unsafe {
        let writer = core::ptr::addr_of!(WRITER);
        ((*writer).column, (*writer).row)
    }
}

pub fn _print(arguments: fmt::Arguments) {
    if crate::pty::current().is_some() {crate::pty::print(arguments);return;}
    unsafe {
        let writer = core::ptr::addr_of_mut!(WRITER);
        let _ = (*writer).write_fmt(arguments);
    }
    refresh();
}
pub fn write_bytes(bytes: &[u8]) {
    if crate::pty::current().is_some() {crate::pty::write(bytes);return;}
    let writer = core::ptr::addr_of_mut!(WRITER);
    for &byte in bytes {
        unsafe { (*writer).write_byte(byte); }
    }
    refresh();
}
/// Number of times the VGA text buffer has scrolled since startup or clear.
pub fn scroll_count() -> usize {
    if let Some(c)=crate::pty::console() {return c.scrolls;}
    unsafe {
        let writer = core::ptr::addr_of!(WRITER);
        (*writer).scroll_count
    }
}
