//! xHCI 1.2, sections 4.22.1 and 7.1.2.
pub const BIOS_OWNED: u32 = 1 << 16;
pub const OS_OWNED: u32 = 1 << 24;
const PRESERVE: u32 = (0b111 << 1) | (0xff << 5) | (0b111 << 17);
const CLEAR_EVENTS: u32 = 7 << 29;

pub fn claim(
    read: impl Fn() -> u32,
    write_request: impl Fn(bool),
    wait: impl FnOnce(&mut dyn FnMut() -> bool) -> bool,
) -> bool {
    let already_requested = read() & OS_OWNED != 0;
    if !already_requested { write_request(true); }
    let mut released = || read() & (BIOS_OWNED | OS_OWNED) == OS_OWNED;
    if wait(&mut released) { return true; }
    if !already_requested { write_request(false); }
    false
}

pub fn disable_legacy_smis(control: u32) -> u32 {
    (control & PRESERVE) | CLEAR_EVENTS
}
