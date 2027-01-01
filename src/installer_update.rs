//! Back up only paths supplied by the update media before changing /APPS.
use super::{AppCopy, Error, Result};
use crate::{fat32::Fat32, fs_path::Path, loader::Frames, stream_protocol::MAX_FILE};

const BACKUP: &str = "/SYSBAK";
const PLAN: &str = "/SYSBAK/PLAN.DAT";
const OWNER: &str = "/SYSBAK/UPDATE.ID";
const MAGIC: &[u8; 4] = b"XUP1";
const ENTRY: usize = 107;
const LIMIT: usize = 64;
const PLAN_BYTES: usize = 4 + ENTRY * LIMIT;

#[derive(Clone, Copy, PartialEq)]
enum Action { Keep = 0, Restore = 1, RemoveFile = 2, RemoveFolder = 3 }

fn backup_name(index: usize) -> [u8; 16] {
    let mut bytes = *b"/SYSBAK/F00.BAK ";
    bytes[9] = b'0' + (index / 10) as u8;
    bytes[10] = b'0' + (index % 10) as u8;
    bytes
}
fn backup_file(name: &[u8; 16]) -> &str {
    core::str::from_utf8(&name[..15]).unwrap()
}

fn name(bytes: &[u8]) -> Result<&str> {
    core::str::from_utf8(bytes).map_err(|_| Error::Corrupt)
}

pub(super) fn can_stage(data: &Fat32<'_>) -> bool {
    let mut empty = true;
    match data.list_entries(BACKUP, |entry, _, _| {
        if entry[0] != b'.' { empty = false; }
    }) {
        Ok(()) => empty,
        Err(Error::NotFound) => true,
        Err(_) => false,
    }
}

fn image(data: &Fat32<'_>, path: &str, scratch: &mut [u8]) -> Result<usize> {
    data.read(path, 0, scratch, MAX_FILE, true)
}

fn action(data: &Fat32<'_>, app: &AppCopy, path: &str, scratch: &mut [u8]) -> Result<Action> {
    if app.path.depth == 1 { return Ok(Action::Keep); }
    if let Some(frames) = &app.frames {
        match data.file_size(path) {
            Ok(size) if size <= MAX_FILE => {
                if size == app.size {
                    let incoming = unsafe { core::slice::from_raw_parts(frames.base() as *const u8, size) };
                    if image(data, path, scratch)? == size && &scratch[..size] == incoming {
                        return Ok(Action::Keep);
                    }
                }
                Ok(Action::Restore)
            }
            Ok(_) => Err(Error::ImageTooLarge),
            Err(Error::NotFound) => Ok(Action::RemoveFile),
            Err(error) => Err(error),
        }
    } else {
        match data.is_directory(path) {
            Ok(()) => Ok(Action::Keep),
            Err(Error::NotFound) => Ok(Action::RemoveFolder),
            Err(error) => Err(error),
        }
    }
}

pub(super) fn backup(data: &Fat32<'_>, apps: &[Option<AppCopy>; LIMIT], scratch: &mut [u8]) -> Result<u64> {
    if !can_stage(data) { return Err(Error::Exists); }
    let frames = Frames::new(PLAN_BYTES.div_ceil(4096)).ok_or(Error::OutOfMemory)?;
    let plan = unsafe { core::slice::from_raw_parts_mut(frames.base() as *mut u8, PLAN_BYTES) };
    plan[..4].copy_from_slice(MAGIC);
    let mut end = 4;
    let mut changed = 0;
    for (index, app) in apps.iter().enumerate().filter_map(|(i, entry)| entry.as_ref().map(|app| (i, app))) {
        let mut encoded = [0; 105];
        let len = app.path.encode(&mut encoded);
        let action = action(data, app, name(&encoded[..len])?, scratch)?;
        if action == Action::Keep { continue; }
        changed |= 1u64 << index;
        let record = &mut plan[end..end + ENTRY];
        record.fill(0);
        record[0] = action as u8;
        record[1] = len as u8;
        record[2..2+len].copy_from_slice(&encoded[..len]);
        end += ENTRY;
    }
    match data.mkdir(BACKUP) {
        Ok(()) | Err(Error::Exists) => (),
        Err(error) => return Err(error),
    }
    data.save_image(OWNER, MAGIC)?;
    crate::debug::write_str("Update recovery: backup staging started\n");
    for (index, entry) in plan[4..end].chunks_exact(ENTRY).enumerate() {
        if entry[0] != Action::Restore as u8 { continue; }
        let n = image(data, name(&entry[2..2+usize::from(entry[1])])?, scratch)?;
        data.save_image(backup_file(&backup_name(index)), &scratch[..n])?;
    }
    data.save_image(PLAN, &plan[..end])?;
    Ok(changed)
}

pub(super) fn apply(data: &Fat32<'_>, apps: &[Option<AppCopy>; LIMIT], changed: u64) -> Result<()> {
    let mut wrote_first = false;
    for (index, app) in apps.iter().enumerate().filter_map(|(i, entry)| entry.as_ref().map(|app| (i, app))) {
        if changed & (1u64 << index) == 0 { continue; }
        let mut encoded = [0; 105];
        let len = app.path.encode(&mut encoded);
        let path = name(&encoded[..len])?;
        if let Some(frames) = &app.frames {
            let bytes = unsafe { core::slice::from_raw_parts(frames.base() as *const u8, app.size) };
            data.save_image(path, bytes)?;
        } else {
            match data.mkdir(path) { Ok(()) | Err(Error::Exists) => (), Err(error) => return Err(error) }
        }
        if !wrote_first {
            crate::debug::write_str("Update recovery: first app change written\n");
            wrote_first = true;
        }
    }
    Ok(())
}

pub(super) fn restore(data: &Fat32<'_>, scratch: &mut [u8]) -> Result<()> {
    let frames = Frames::new(PLAN_BYTES.div_ceil(4096)).ok_or(Error::OutOfMemory)?;
    let plan = unsafe { core::slice::from_raw_parts_mut(frames.base() as *mut u8, PLAN_BYTES) };
    let n = match image(data, PLAN, plan) {
        Ok(n) => n,
        Err(Error::NotFound) => return Ok(()), // Kernel-only backup from an older updater.
        Err(error) => return Err(error),
    };
    if n < 4 || &plan[..4] != MAGIC || (n - 4) % ENTRY != 0 { return Err(Error::Corrupt); }
    let entries = &plan[4..n];
    for (index, entry) in entries.chunks_exact(ENTRY).enumerate() {
        let len = usize::from(entry[1]);
        if !(1..=3).contains(&entry[0]) || !(7..=105).contains(&len) { return Err(Error::Corrupt); }
        let text = name(&entry[2..2+len])?;
        let path = Path::parse(text, &Path::ROOT)?;
        let mut encoded = [0; 105];
        let used = path.encode(&mut encoded);
        if !text.starts_with("/APPS/") || &encoded[..used] != text.as_bytes() { return Err(Error::Corrupt); }
        if entries[..index*ENTRY].chunks_exact(ENTRY).any(|earlier| earlier[1..] == entry[1..]) {
            return Err(Error::Corrupt);
        }
        if entry[0] == Action::Restore as u8 {
            image(data, backup_file(&backup_name(index)), scratch)?;
        }
    }
    // Reverse order removes new files and child directories before parents.
    for (index, entry) in entries.chunks_exact(ENTRY).enumerate().rev() {
        let path = name(&entry[2..2+usize::from(entry[1])])?;
        let outcome = if entry[0] == Action::Restore as u8 {
            let n = image(data, backup_file(&backup_name(index)), scratch)?;
            data.save_image(path, &scratch[..n])
        } else if entry[0] == Action::RemoveFile as u8 {
            match data.delete(path) { Err(Error::NotFound) => Ok(()), result => result }
        } else {
            // Keep any folder the user has since populated.
            match data.rmdir(path) {
                Err(Error::NotFound | Error::DirectoryNotEmpty) => Ok(()),
                result => result,
            }
        };
        outcome?;
    }
    Ok(())
}

pub(super) fn cleanup_after_rollback(data: &Fat32<'_>) -> Result<()> {
    // Once the plan is removed, rollback can skip replay and finish cleanup
    // on the next boot. The ownership marker also covers interrupted staging.
    match data.delete(PLAN) {
        Ok(()) => (),
        Err(Error::NotFound) => {
            let mut marker = [0; 4];
            match image(data, OWNER, &mut marker) {
                Ok(4) if &marker == MAGIC => (),
                Err(Error::NotFound) => return Ok(()),
                Ok(_) => return Err(Error::Corrupt),
                Err(error) => return Err(error),
            }
        }
        Err(error) => return Err(error),
    }
    for index in 0..LIMIT {
        match data.delete(backup_file(&backup_name(index))) {
            Ok(()) | Err(Error::NotFound) => (),
            Err(error) => return Err(error),
        }
    }
    match data.delete(OWNER) {
        Ok(()) | Err(Error::NotFound) => (),
        Err(error) => return Err(error),
    }
    data.rmdir(BACKUP)
}
