use std::cell::Cell;
#[path = "../src/xhci_ownership.rs"]
mod ownership;
use ownership::{BIOS_OWNED, OS_OWNED, claim, disable_legacy_smis};

#[test]
fn requests_os_ownership_and_waits_for_firmware_to_clear_its_own_bit() {
    let registers = Cell::new(BIOS_OWNED);
    assert!(claim(|| registers.get(),
        |request| registers.set(registers.get() | if request { OS_OWNED } else { 0 }),
        |ready| {
            assert_eq!(registers.get(), BIOS_OWNED | OS_OWNED);
            assert!(!ready());
            registers.set(OS_OWNED);
            ready()
        }));
    assert_eq!(registers.get(), OS_OWNED);
    assert_eq!(disable_legacy_smis(u32::MAX), 0xe00e_1fee);
}

#[test]
fn timeout_withdraws_only_the_new_os_request() {
    let registers = Cell::new(BIOS_OWNED);
    assert!(!claim(|| registers.get(),
        |request| registers.set((registers.get() & !OS_OWNED) | if request { OS_OWNED } else { 0 }),
        |ready| ready()));
    assert_eq!(registers.get(), BIOS_OWNED);
}
