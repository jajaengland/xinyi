// Shared bounded directory-listing ABI; unused slots and padding are initialized.
pub const HIDE_VOLUME_FOLDER: u32 = 1 << 15;
pub const USB_VOLUME_LIMIT: usize = 8;

pub fn usb_volume_index(name: &[u8]) -> Option<usize> {
    match name {
        b"USB" => Some(0),
        [b'U', b'S', b'B', digit @ b'2'..=b'8'] => Some(usize::from(*digit - b'1')),
        _ => None,
    }
}

pub fn is_usb_path(path: &[u8]) -> bool {
    path.strip_prefix(b"/VOLUMES/").is_some_and(|rest| {
        rest.split(|&b| b == b'/').next().and_then(usb_volume_index).is_some()
    })
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Entry {
    pub name: [u8; 12],
    pub length: u32,
    pub size: u32,
    pub flags: u32,
}
impl Entry {
    /// Mounted-volume listings carry an ASCII drive letter in flags bits 8–15.
    pub fn drive_letter(&self, fallback: u8) -> u8 {
        let letter = (self.flags >> 8) as u8;
        if letter.is_ascii_uppercase() { letter } else { fallback }
    }

    pub const EMPTY: Self = Self {
        name: [0; 12],
        length: 0,
        size: 0,
        flags: 0,
    };
}
#[repr(C)]
pub struct Listing {
    pub entries: [Entry; 32],
    pub count: u32,
    pub total: u32,
}
impl Listing {
    pub const fn new() -> Self {
        Self {
            entries: [Entry::EMPTY; 32],
            count: 0,
            total: 0,
        }
    }
}
const _: () = assert!(core::mem::size_of::<Listing>() == 776);

#[repr(C)]
pub struct Transfer {
    pub source: [u8; 105],
    pub destination: [u8; 105],
    pub source_length: u16,
    pub destination_length: u16,
    pub operation: u16,
    pub volume: u32,
}
const _: () = assert!(core::mem::size_of::<Transfer>() == 220);

#[repr(C)]
#[derive(Clone, Copy)]
pub struct FileClipboard {
    pub paths: [[u8; 105]; 32],
    pub lengths: [u16; 32],
    pub flags: [u8; 32],
    pub count: u16,
    pub cut: u16,
    pub volume: u32,
    pub version: u32,
}
impl FileClipboard {
    pub const fn new() -> Self {
        Self {
            paths: [[0; 105]; 32],
            lengths: [0; 32],
            flags: [0; 32],
            count: 0,
            cut: 0,
            volume: 0,
            version: 0,
        }
    }
}
const _: () = assert!(core::mem::size_of::<FileClipboard>() == 3468);
