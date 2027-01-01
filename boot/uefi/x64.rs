#![no_std]
#![no_main]
// The EFI application and early kernel share a resident image. Once the final
// map key is accepted the kernel has no dependency on firmware boot services.
use core::{arch::asm, ptr, slice};
#[allow(dead_code)]
#[path = "../../src/debug.rs"]
mod debug;
#[allow(dead_code)]
#[path = "../../src/display_layout.rs"]
mod display_layout;
mod firmware;
#[allow(dead_code)]
#[path = "../../src/input_order.rs"]
mod input_order;
#[path = "../../src/key_codes.rs"]
mod key_codes;
#[allow(dead_code)]
#[path = "../../src/keyboard.rs"]
mod keyboard;
#[path = "../../src/x64/kernel.rs"]
mod kernel;
#[path = "../../src/ui_font.rs"]
mod ui_font;

const MAP_BYTES: usize = 256 * 1024;
const STACK_BYTES: usize = 64 * 1024;
const ERROR: usize = 1 << 63;

#[no_mangle]
unsafe extern "efiapi" fn efi_main(image: usize, system: usize) -> usize {
    let bs = firmware::at(system, 96);
    let Some((video, _)) = firmware::framebuffer(bs, Some((1024, 768))) else {
        return ERROR | 3;
    };
    // AllocateAnyPages, EfiLoaderData. Keep the stack and handoff out of
    // executable firmware code pages and the conventional memory pool.
    let allocate: extern "efiapi" fn(u32, u32, usize, &mut u64) -> usize =
        core::mem::transmute(firmware::at(bs, 40));
    let mut base = 0;
    let status = allocate(0, 2, (MAP_BYTES + STACK_BYTES + 8192) / 4096, &mut base);
    if status != 0 {
        return status;
    }
    let handoff = base as *mut kernel::BootInfo;
    let map = base as usize + 4096;
    let stack = map + MAP_BYTES + 4096 + STACK_BYTES;
    let get_map: extern "efiapi" fn(&mut usize, usize, &mut usize, &mut usize, &mut u32) -> usize =
        core::mem::transmute(firmware::at(bs, 56));
    let exit: extern "efiapi" fn(usize, usize) -> usize =
        core::mem::transmute(firmware::at(bs, 232));
    for _ in 0..3 {
        let (mut size, mut key, mut stride, mut version) = (MAP_BYTES, 0, 0, 0);
        let status = get_map(&mut size, map, &mut key, &mut stride, &mut version);
        if status != 0 {
            return status;
        }
        if stride < 40 || size > MAP_BYTES || size % stride != 0 || version != 1 {
            return ERROR | 3;
        }
        let bytes = slice::from_raw_parts(map as *const u8, size);
        ptr::write(
            handoff,
            kernel::BootInfo {
                video,
                guard: (map+MAP_BYTES) as u64,
                bytes,
                stride,
            },
        );
        let result = exit(image, key);
        if result == 0 {
            asm!("cli","cld","mov rsp, {stack}","call {entry}","ud2",
                stack=in(reg) stack,entry=sym kernel::start,in("rdi") handoff,options(noreturn));
        }
        if result != (ERROR | 2) {
            return result;
        }
    }
    ERROR | 2
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    debug::write_fmt(format_args!("Xinyi x64 panic: {}\n", info));
    loop {
        unsafe { asm!("cli; hlt", options(nomem, nostack)) }
    }
}
