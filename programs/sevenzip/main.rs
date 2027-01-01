#![no_std]
#![no_main]

#[path = "../../sdk/xinyi.rs"]
mod xinyi;

use core::alloc::{GlobalAlloc, Layout};
use core::fmt::{self, Write};
use core::{ptr, slice, str};

static HEAP: xinyi::heap::Allocator = xinyi::heap::Allocator::new();
const MAX_NAME_UNITS: usize = 256;
const ALLOC_ALIGNMENT: usize = 16;

struct Input<'a> {
    path: &'a [u8],
    volume: u32,
}

extern "C" {
    fn sevenzip_run(input: *const (), length: u32, test: i32, entries: *mut u32) -> i32;
}

#[no_mangle]
unsafe extern "C" fn xinyi_archive_read(
    input: *const (),
    offset: u32,
    data: *mut u8,
    length: usize,
) -> i32 {
    let input = &*input.cast::<Input<'_>>();
    let count = length.min(xinyi::files::MAX_CHUNK);
    let output = slice::from_raw_parts_mut(data, count);
    xinyi::files::read_at_on(input.path, offset, output, input.volume)
}

#[no_mangle]
unsafe extern "C" fn xinyi_archive_alloc(size: usize) -> *mut u8 {
    let Some(layout) = size
        .checked_add(ALLOC_ALIGNMENT)
        .and_then(|length| Layout::from_size_align(length, ALLOC_ALIGNMENT).ok())
    else {
        return ptr::null_mut();
    };
    if size == 0 {
        return ptr::null_mut();
    }
    let base = HEAP.alloc(layout);
    if base.is_null() {
        return base;
    }
    base.cast::<usize>().write(layout.size());
    base.add(ALLOC_ALIGNMENT)
}

#[no_mangle]
unsafe extern "C" fn xinyi_archive_free(data: *mut u8) {
    if !data.is_null() {
        let base = data.sub(ALLOC_ALIGNMENT);
        let size = base.cast::<usize>().read();
        HEAP.dealloc(
            base,
            Layout::from_size_align_unchecked(size, ALLOC_ALIGNMENT),
        );
    }
}

struct Terminal {
    bytes: [u8; 512],
    len: usize,
}

impl Terminal {
    const fn new() -> Self {
        Self {
            bytes: [0; 512],
            len: 0,
        }
    }

    fn flush(&mut self) -> fmt::Result {
        let bytes = &self.bytes[..self.len];
        self.len = 0;
        if bytes.is_empty() || xinyi::write(bytes) == bytes.len() as i32 {
            Ok(())
        } else {
            Err(fmt::Error)
        }
    }
}

impl Write for Terminal {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let mut bytes = text.as_bytes();
        while !bytes.is_empty() {
            if self.len == self.bytes.len() {
                self.flush()?;
            }
            let count = bytes.len().min(self.bytes.len() - self.len);
            self.bytes[self.len..self.len + count].copy_from_slice(&bytes[..count]);
            self.len += count;
            bytes = &bytes[count..];
        }
        Ok(())
    }
}

#[no_mangle]
unsafe extern "C" fn xinyi_archive_entry(
    name: *const u16,
    units: usize,
    size: u64,
    directory: i32,
) {
    let mut out = Terminal::new();
    if directory != 0 {
        let _ = write!(out, "       DIR  ");
    } else {
        let _ = write!(out, "{size:>10}  ");
    }
    match units {
        0 | 1 => {
            let _ = out.write_str("(unnamed)");
        }
        2..=MAX_NAME_UNITS => {
            let name = slice::from_raw_parts(name, units - 1);
            for character in char::decode_utf16(name.iter().copied()) {
                let ch = character.unwrap_or(char::REPLACEMENT_CHARACTER);
                if (ch.is_ascii_graphic() && ch != '\\') || ch == ' ' {
                    let _ = out.write_char(ch);
                } else {
                    let _ = write!(out, "\\u{{{:x}}}", u32::from(ch));
                }
            }
        }
        _ => {
            let _ = out.write_str("(name exceeds 255 UTF-16 units)");
        }
    }
    let _ = out.write_str("\n");
    let _ = out.flush();
}

fn parse(arguments: &[u8]) -> Option<(bool, &[u8])> {
    let arguments = str::from_utf8(arguments).ok()?.trim();
    let (command, path) = arguments.split_once(char::is_whitespace)?;
    let path = path.trim();
    let path = path
        .strip_prefix('"')
        .and_then(|quoted| quoted.strip_suffix('"'))
        .unwrap_or(path);
    let test = match command {
        "l" | "list" | "1" => false,
        "t" | "test" => true,
        _ => return None,
    };
    (!path.is_empty()).then_some((test, path.as_bytes()))
}

fn main() -> u32 {
    let mut arguments = [0; 128];
    let length = xinyi::arguments(&mut arguments);
    let Some((test, path)) = usize::try_from(length)
        .ok()
        .and_then(|length| arguments.get(..length))
        .and_then(parse)
    else {
        xinyi::print("Usage: 7zip <list|test> ARCHIVE.7Z\n");
        xinyi::print("Example: 7zip list /TEST/SAMPLE.7Z\n");
        return 2;
    };
    let input = Input {
        path,
        volume: xinyi::directory::volume(),
    };
    let length = xinyi::files::stream_size_on(input.path, input.volume);
    if length == -27 || length > xinyi::files::MAX_STREAM_FILE as i32 {
        xinyi::print("7-Zip: Archive exceeds Xinyi's 1 MiB input limit.\n");
        return 1;
    }
    if length < 0 {
        xinyi::print("7-Zip: Could not open the archive. Check the path and drive.\n");
        return 1;
    }
    let mut entries = 0;
    // The C decoder holds the input reference only for the duration of the call.
    let result = unsafe {
        sevenzip_run(
            ptr::from_ref(&input).cast(),
            length as u32,
            i32::from(test),
            &mut entries,
        )
    };
    let mut out = Terminal::new();
    if result == 0 {
        let verb = if test {
            "Archive test passed"
        } else {
            "Archive listed"
        };
        let _ = writeln!(out, "{verb} ({entries} entries).");
        let _ = out.flush();
        return 0;
    }
    let message = match result {
        1 | 3 | 16 => "Archive data is damaged or failed its checksum.",
        2 => "Archive needs more than the available 1 MiB of working memory.",
        4 => "Archive compression or encryption is unsupported.",
        6 => "Archive is truncated.",
        8 => "Could not read archive data.",
        17 => "File is not a readable 7z archive.",
        100 => "Archive exceeds the 4,096-entry or 8 MiB unpacked test limit.",
        _ => "Archive could not be processed.",
    };
    let _ = writeln!(out, "7-Zip: {message}");
    let _ = out.flush();
    1
}
