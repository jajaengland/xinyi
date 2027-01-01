#![no_std]
#![no_main]

mod debug;
mod power;
mod acpi_sleep;
mod gdt;
mod interrupts;
mod syscall_frame;
mod key_codes;
mod keyboard;
mod multiboot;
mod paging;
mod phys;
mod rtc;
mod monotonic;
mod clock_model;
mod task;
mod usermode;
mod user_buffer;
mod user_memory;
mod elf;
mod terminal;
mod speaker;
mod audio;
mod audio_model;
mod hda;
mod hardware;
mod xhci;
mod ahci_check;
mod graphics_timing;
mod hardware_model;
mod sound_model;
mod system_sounds;
mod stream_protocol;
mod permissions;
mod program_image;
mod load_model;
mod files_api;
mod clipboard;
mod file_clipboard;
mod theme;
mod bmp;
mod wallpaper_model;
mod wallpaper;
mod theme_model;
mod terminal_service;
mod directory_api;
mod directory_protocol;
mod shell;
mod pty;
mod pty_model;
mod bios;
mod bios_disk;
mod vbe;
mod vbe_mode;
mod canvas;
mod graphics;
mod display;
mod display_layout;
mod ps2;
mod mouse;
mod mouse_packet;
mod message_dialog;
mod mouse_ui;
mod desktop_ui;
mod desktop_shell;
mod desktop_paint;
mod app_catalog;
mod app_manifest;
mod app_metadata;
mod app_access;
mod app_access_disk;
mod app_install;
mod app_tree;
mod cpu_context;
mod scheduler_model;
mod monitor;
mod monitor_protocol;
mod multitask;
mod multi_window;
mod ui_font;
mod window_protocol;
mod pixel_protocol;
mod pixel_copy;
mod window_queue;
mod app_window_ui;
mod window_api;
mod input_order;
mod vfs;
mod loader;
mod blockdev;
mod block_cache;
mod fat16;
mod fat32;
mod fs_path;
mod ata;
mod ata_poll;
mod ata_capacity;
mod idle;
mod pci;
mod rtl8139;
mod net_model;
mod network;
mod disk_target;
mod diskfs;
mod deferred_io;
mod disk_io;
mod installer;
mod setup;
mod bootdisk;
mod vga;

use core::panic::PanicInfo;
#[macro_export]
macro_rules! print {
    ($($arg:tt)*) => {
        $crate::vga::_print(core::format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! println {
    () => {
        $crate::vga::_print(core::format_args!("\n"))
    };
    ($($arg:tt)*) => {{
        $crate::vga::_print(core::format_args!($($arg)*));
        $crate::vga::_print(core::format_args!("\n"));
    }};
}

mod shell_commands;

#[no_mangle]
pub extern "C" fn rust_main(magic: u32, info_addr: u32) -> ! {
    // Preserve bootloader-provided memory information before anything else.
    multiboot::init(magic, info_addr);
    diskfs::restore_boot_target();

    // Install the kernel-owned GDT before relying on any segment selectors.
    gdt::init();

    // Enable identity-mapped paging before installing handlers so every
    // kernel structure is reachable through the final address space.
    let paging_result = paging::init();

    // Build the physical frame bitmap from the boot memory map.
    let phys_stats = phys::init();

    // Initialize task management
    task::init();

    // Initialize virtual filesystem
    vfs::init();

    // Install CPU exception and hardware IRQ handlers.
    interrupts::init();

    // Remap the PIC and configure the PIT while interrupts remain disabled.
    bios::init();
    monotonic::init();
    interrupts::remap_pic();
    interrupts::init_pit();

    // Enable CPU interrupts only after the handlers and timer are ready.
    unsafe {
        core::arch::asm!("sti", options(nomem, nostack));
    }

    vga::clear_screen();

    if let Err(reason) = paging_result {
        println!("Paging disabled: {}", reason);
        println!();
    }

    if phys_stats.available_frames == 0 {
        println!("Warning: no physical frames are available.");
        println!();
    }

    println!("Welcome to Xinyi.");
    println!("32-bit Rust kernel");
    println!("Type 'help' to see commands.");
    hardware::init();
    diskfs::startup_mount();
    theme::load();
    display::load();
    power::init();
    audio::init();
    network::init();
    graphics_timing::init();
    system_sounds::load();
    system_sounds::play(system_sounds::Event::Startup);
    println!();

    if diskfs::boot_menu() {
        while setup::choose_installer() { setup::run(); }
        multitask::desktop();
    } else if diskfs::boot_selected() && diskfs::file_size("/SETUP.CFG") == Ok(5) {
        let mut mode = [0; 5];
        if diskfs::read_at("/SETUP.CFG", 0, &mut mode) == Ok(5) && &mode == b"setup" {
            setup::run();
        } else {
            multitask::desktop();
        }
    } else {
        multitask::desktop();
    }
    // Returning from the desktop (or unsupported graphics) keeps diagnostics usable.
    debug::write_str("Boot: console ready\n");
    shell::Shell::physical()
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    pty::set_current(None);
    graphics::restore();
    println!();
    println!("Xinyi: kernel panic!");
    println!("{}", info.message());

    // Mirror the panic to the debug console so a headless or automated run
    // still reports why the kernel stopped.
    debug::write_str("Xinyi panic: ");
    debug::write_fmt(format_args!("{}", info.message()));

    if let Some(location) = info.location() {
        println!(
            "Location: {}:{}:{}",
            location.file(),
            location.line(),
            location.column()
        );
        debug::write_str(" at ");
        debug::write_str(location.file());
        debug::write_str(":");
        debug::write_u32(location.line());
        debug::write_str(":");
        debug::write_u32(location.column());
    }

    debug::write_str("\r\n");
    println!("System halted.");

    loop {
        unsafe {
            core::arch::asm!("cli; hlt", options(nomem, nostack));
        }
    }
}
