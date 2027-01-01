use crate::{bootdisk::{FileSystem, InstallPlan}, canvas::Canvas, diskfs, graphics, installer, keyboard::Key};
use crate::fat32::gpt::{FreshLayout, InstallPreview, Kind, Partition, Table};
use core::fmt::{self, Write};

const INK: u32 = 0x172e43;
const BLUE: u32 = 0x245f83;
const AMBER: u32 = 0x8a400d;
const ROWS: usize = 8;

struct Line { bytes: [u8; 88], len: usize }
impl Write for Line {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let n = text.len().min(self.bytes.len() - self.len);
        self.bytes[self.len..self.len + n].copy_from_slice(&text.as_bytes()[..n]);
        self.len += n;
        Ok(())
    }
}
fn label(c: &mut Canvas<'_>, y: i32, color: u32, text: fmt::Arguments<'_>) {
    let mut line = Line { bytes: [0; 88], len: 0 };
    let _ = line.write_fmt(text);
    c.label(84, y, 632, color, &line.bytes[..line.len]);
}

#[derive(Clone, Copy)]
enum Page { Drives, BootMode, LegacyFs, Partitions, PartitionReview(InstallPreview, bool), PartitionFailed, Maintenance(InstallPreview, installer::UpdateOptions), KernelReview(InstallPreview, bool), FreshGpt(FreshLayout), Preparing, Review(InstallPlan), Installing(usize, usize), Done, Failed(&'static str) }

struct Wizard {
    drives: [Option<([u8; 40], u32)>; 16],
    numbers: [usize; 16],
    count: usize,
    selected: usize,
    page: Page,
    partitions: Table,
    partition: usize,
    fresh_gpt: bool,
    cursor: (i32, i32),
}

impl Wizard {
    fn selected_partition(&self) -> Option<&Partition> {
        self.partitions.iter().flatten().nth(self.partition)
    }

    fn review_partition(&mut self) {
        let Some(&target) = self.selected_partition().filter(|part| part.kind == Kind::Data) else { return; };
        self.page = match diskfs::installer_partition_plan(self.numbers[self.selected] + 1, target) {
            Ok(preview) => {
                crate::debug::write_fmt(format_args!("Setup: selected GPT partition {} preview ready\n", target.number));
                let ready = installer::has_efi_loader() && installer::check_partition(self.numbers[self.selected] + 1, preview).is_ok();
                if ready {
                    Page::PartitionReview(preview, true)
                } else {
                    let options = installer::kernel_update_options(self.numbers[self.selected] + 1, preview);
                    if options.update || options.rollback {
                        crate::debug::write_str("Setup: kernel maintenance ready\n");
                        Page::Maintenance(preview, options)
                    } else { Page::PartitionReview(preview, false) }
                }
            }
            Err(_) => Page::PartitionFailed,
        };
    }

    fn review_fresh_gpt(&mut self) {
        self.page = if !self.fresh_gpt {
            Page::Failed("Whole-disk UEFI install requires an EFI loader and CPU random number support.")
        } else {
            match installer::preview_fresh_gpt(self.numbers[self.selected] + 1) {
                Ok(layout) => {
                    crate::debug::write_str("Setup: whole-disk GPT review ready\n");
                    Page::FreshGpt(layout)
                }
                Err(error) => Page::Failed(error.message()),
            }
        };
    }

    fn choose_uefi(&mut self) {
        let drive = self.numbers[self.selected] + 1;
        match diskfs::installer_partitions(drive) {
            Ok(Some(table)) => {
                self.partitions = table;
                self.partition = 0;
                self.page = Page::Partitions;
                crate::debug::write_str("Setup: GPT partitions ready\n");
                if let Ok(plan) = installer::find_installed_partition(drive, &self.partitions) {
                    if let Some(index) = self.partitions.iter().flatten().position(|entry| *entry == plan.data) {
                        self.partition = index;
                        let options = installer::kernel_update_options(drive, plan);
                        self.page = Page::Maintenance(plan, options);
                        crate::debug::write_str("Setup: recognised installed Xinyi automatically\n");
                        crate::debug::write_str("Setup: kernel maintenance ready\n");
                    }
                }
            }
            Ok(None) => self.review_fresh_gpt(),
            Err(_) => self.page = Page::Failed("Cannot read the disk layout. Choose another drive."),
        }
    }

    fn prepare(&mut self, filesystem: FileSystem) {
        self.page = Page::Preparing;
        self.render();
        self.page = match installer::prepare_legacy(Some(self.numbers[self.selected]+1), filesystem) {
            Ok(plan) => {
                crate::debug::write_str("Setup: review ready\n");
                Page::Review(plan)
            }
            Err(error) => Page::Failed(error.message()),
        };
    }

    fn render(&self) {
        graphics::paint(|c| {
            c.rect(0, 0, graphics::width() as i32, graphics::height() as i32, 0x20374d);
            c.rect(56, 55, 688, 490, 0xf1f5f9);
            c.rect(56, 55, 688, 68, BLUE);
            label(c, 80, 0xffffff, format_args!("Install Xinyi"));
            let (heading, back, next) = match self.page {
                Page::Drives => ("Choose a destination drive", "Cancel", if self.count > 0 { "Continue" } else { "" }),
                Page::BootMode => ("Choose how Xinyi will boot", "Back", "UEFI (U)"),
                Page::LegacyFs => ("Choose a Legacy BIOS filesystem", "Back", "FAT32 (F)"),
                Page::Partitions => ("Choose a GPT partition to preview", "Back",
                    if self.selected_partition().is_some_and(|part| part.kind == Kind::Data) { "Review partition" } else { "" }),
                Page::PartitionReview(_, ready) => ("Review the selected-partition installation", "Back", if ready { "Install now" } else { "" }),
                Page::PartitionFailed => ("Selected partition cannot be previewed", "Back", ""),
                Page::Maintenance(_, options) => ("Maintain installed Xinyi", "Back", if options.update { "Review update" } else { "" }),
                Page::KernelReview(_, rollback) => (if rollback { "Review Xinyi rollback" } else { "Review Xinyi update" }, "Back",
                    if rollback { "Restore version" } else { "Update Xinyi" }),
                Page::FreshGpt(_) => ("Review whole-disk UEFI install", "Back", "Erase & install"),
                Page::Preparing => ("Reading the installation source and destination...", "", ""),
                Page::Review(_) => ("Review Legacy BIOS installation", "Back", "Install now"),
                Page::Installing(..) => ("Installing Xinyi. Keep the computer powered on.", "", ""),
                Page::Done => ("Installation complete", "Exit", "Reboot"),
                Page::Failed(_) => ("Installation could not continue", "Back", ""),
            };
            label(c, 146, INK, format_args!("{}", heading));
            match self.page {
                Page::Drives if self.count == 0 => label(c, 191, INK, format_args!("No supported destination drive found.")),
                Page::Drives => {
                    let first = self.selected / ROWS * ROWS;
                    for (row, &index) in self.numbers[first..self.count.min(first + ROWS)].iter().enumerate() {
                        let y = 181 + row as i32 * 33;
                        let active = first + row == self.selected;
                        let (model, sectors) = self.drives[index].unwrap();
                        c.rect(80, y, 640, 30, if active { BLUE } else { 0xe2ebf2 });
                        label(c, y+7, if active { 0xffffff } else { INK }, format_args!("Drive {}   {}   {} MiB", index+1, model_name(&model), sectors/2048));
                    }
                    label(c, 462, INK, format_args!("Use Up/Down or click a drive. Then choose Continue."));
                }
                Page::BootMode => {
                    let drive = self.numbers[self.selected];
                    let (model, sectors) = self.drives[drive].unwrap();
                    label(c, 190, INK, format_args!("Destination: Drive {}   {}   {} MiB", drive + 1, model_name(&model), sectors / 2048));
                    label(c, 240, INK, format_args!("Legacy BIOS uses the MBR bootloader with FAT16 or FAT32."));
                    label(c, 280, INK, format_args!("UEFI uses GPT, a FAT32 data volume, and an EFI System Partition."));
                    label(c, 350, INK, format_args!("Match the firmware mode you will use to boot the installed drive."));
                    c.rect(330, 500, 140, 32, BLUE);
                    c.label(342, 508, 116, 0xffffff, b"Legacy BIOS (B)");
                }
                Page::LegacyFs => {
                    label(c, 200, INK, format_args!("FAT16 works on small drives and uses a volume up to about 2 GiB."));
                    label(c, 238, INK, format_args!("FAT32 uses most of the drive and requires at least about 34 MiB."));
                    label(c, 292, AMBER, format_args!("Changing the filesystem replaces existing partitions and files."));
                    c.rect(330, 500, 140, 32, BLUE);
                    c.label(342, 508, 116, 0xffffff, b"FAT16 (B)");
                }
                Page::Partitions => {
                    let first = self.partition / ROWS * ROWS;
                    for (row, part) in self.partitions.iter().flatten().skip(first).take(ROWS).enumerate() {
                        let y = 181 + row as i32 * 31;
                        let active = first + row == self.partition;
                        c.rect(80, y, 640, 28, if active { BLUE } else { 0xe2ebf2 });
                        let kind = match part.kind {
                            Kind::Data => "Basic Data",
                            Kind::Efi => "EFI System",
                            Kind::Other => "Other",
                        };
                        label(c, y+6, if active { 0xffffff } else { INK },
                              format_args!("Partition {}   {}   {} MiB   starts at LBA {}",
                                           part.number, kind, (part.end-part.start+1)/2048, part.start));
                    }
                    if self.partitions.iter().all(Option::is_none) {
                        label(c, 190, INK, format_args!("This GPT disk has no partitions."));
                    }
                    label(c, 440, INK, format_args!("Select a FAT32 Basic Data partition for the partition preview."));
                    if self.fresh_gpt {
                        label(c, 465, AMBER, format_args!("Erase disk (E) previews creating a fresh UEFI layout."));
                        c.rect(330, 500, 140, 32, AMBER);
                        c.label(342, 508, 116, 0xffffff, b"Erase disk (E)");
                    }
                }
                Page::PartitionReview(plan, ready) => {
                    let drive = self.numbers[self.selected] + 1;
                    label(c, 186, INK, format_args!("Drive {}   FAT32 data partition {}   {} MiB",
                        drive, plan.data.number, (plan.data.end - plan.data.start + 1) / 2048));
                    label(c, 214, INK, format_args!("Data partition sectors: {} through {}", plan.data.start, plan.data.end));
                    if let Some(efi) = plan.efi {
                        label(c, 257, INK, format_args!("EFI System Partition {}   {} MiB", efi.number, (efi.end - efi.start + 1) / 2048));
                        label(c, 285, INK, format_args!("EFI partition sectors: {} through {}", efi.start, efi.end));
                    } else if plan.multiple_efi {
                        label(c, 257, AMBER, format_args!("Multiple EFI System Partitions found. No boot partition selected."));
                    } else {
                        label(c, 257, AMBER, format_args!("No EFI System Partition found on this disk."));
                    }
                    label(c, 335, INK, format_args!("Other partitions outside this preview: {}", plan.other_count));
                    if ready {
                        label(c, 415, INK, format_args!("Creates /APPS and adds EFI/BOOT/BOOTX64.EFI."));
                        label(c, 445, AMBER, format_args!("Choose Install now or press I to write to these partitions."));
                    } else {
                        label(c, 420, AMBER, format_args!("Install requires compatible volumes and the UEFI loader on this USB."));
                        label(c, 445, AMBER, format_args!("An existing /APPS or EFI fallback boot file blocks installation."));
                    }
                }
                Page::PartitionFailed => {
                    label(c, 186, AMBER, format_args!("The selected volume is not readable FAT32, or the disk layout changed."));
                }
                Page::Maintenance(plan, options) => {
                    label(c, 187, INK, format_args!("Drive {}   System partition {}   EFI partition {}",
                        self.numbers[self.selected]+1, plan.data.number, plan.efi.unwrap().number));
                    label(c, 228, INK, format_args!("A matching Xinyi UEFI installation was found."));
                    label(c, 260, INK, format_args!("Updates include the kernel and bundled apps."));
                    if !options.update {
                        label(c, 300, AMBER, format_args!("An in-place update is unavailable on this installation."));
                    }
                    if options.rollback {
                        c.rect(330, 500, 140, 32, BLUE);
                        c.label(342, 508, 116, 0xffffff, b"Review rollback");
                    }
                }
                Page::KernelReview(plan, rollback) => {
                    label(c, 190, INK, format_args!("EFI partition {} and data partition {}.", plan.efi.unwrap().number, plan.data.number));
                    if rollback {
                        label(c, 228, INK, format_args!("Restores the saved kernel and backed-up bundled apps."));
                    } else {
                        label(c, 228, INK, format_args!("Backs up the kernel and bundled app files before updating."));
                    }
                    label(c, 262, INK, format_args!("Files, settings, and apps outside the bundled paths are preserved."));
                    label(c, 456, AMBER, format_args!("Choose the confirmation button or press I to apply."));
                }
                Page::FreshGpt(layout) => {
                    let drive = self.numbers[self.selected];
                    let (model, _) = self.drives[drive].unwrap();
                    label(c, 186, INK, format_args!("Destination: Drive {}   {}   {} MiB", drive + 1, model_name(&model), layout.sectors / 2048));
                    label(c, 226, AMBER, format_args!("All existing partitions, files and operating systems will be lost."));
                    label(c, 258, INK, format_args!("Setup will create a new GPT partition table and two FAT32 volumes."));
                    label(c, 292, INK, format_args!("EFI System: {} MiB", (layout.data_start - layout.efi_start) / 2048));
                    label(c, 322, INK, format_args!("Xinyi Data: {} MiB", (layout.data_end - layout.data_start + 1) / 2048));
                    label(c, 414, INK, format_args!("Boot the installed disk in x64 UEFI mode with Secure Boot off."));
                    label(c, 460, AMBER, format_args!("Choose Erase & install or press I to replace this disk."));
                }
                Page::Review(plan) => {
                    let index = self.numbers[self.selected];
                    let (model, _) = self.drives[index].unwrap();
                    label(c, 186, INK, format_args!("Destination: Drive {}   {}   {} MiB", index+1, model_name(&model), plan.disk_sectors/2048));
                    let fs_name = match plan.filesystem {
                        FileSystem::Fat16 => "FAT16",
                        FileSystem::Fat32 => "FAT32",
                    };
                    if plan.preserve_data {
                        label(c, 226, AMBER, format_args!("The bootloader and matching bundled app files will be replaced."));
                        label(c, 251, INK, format_args!("The existing {} volume and partition table will be kept.", fs_name));
                    } else {
                        label(c, 226, AMBER, format_args!("All existing partitions, files and operating systems will be lost."));
                        label(c, 251, INK, format_args!("Xinyi will create a {} MiB {} partition.", plan.volume_sectors/2048, fs_name));
                    }
                    let outside = plan.disk_sectors.saturating_sub(plan.volume_sectors + crate::fat16::FormatPlan::START);
                    if plan.filesystem == FileSystem::Fat16 && plan.disk_sectors > crate::fat16::FormatPlan::START + crate::fat16::FormatPlan::MAX_VOLUME_SECTORS {
                        label(c, 302, AMBER, format_args!("Capacity warning: at least {} MiB will be unusable by Xinyi.", outside/2048));
                        label(c, 327, AMBER, format_args!("{}", if plan.preserve_data {
                            "Xinyi only uses the existing FAT16 volume."
                        } else { "Space beyond the FAT16 partition will be left unallocated." }));
                    }
                    label(c, 460, INK, format_args!("Choose Install now or press I to write to this drive."));
                }
                Page::Installing(done, total) => {
                    c.rect(84, 240, 632, 16, 0xd8e4ec);
                    c.rect(84, 240, (632 * done / total) as i32, 16, BLUE);
                    label(c, 270, INK, format_args!("{} of {} steps completed", done, total));
                }
                Page::Done => label(c, 190, INK, format_args!("Remove the installation media before booting the installed drive.")),
                Page::Failed(error) => label(c, 190, AMBER, format_args!("{}", error)),
                Page::Preparing => {}
            }
            for (x, caption) in [(84, back), (576, next)] {
                if !caption.is_empty() {
                    c.rect(x, 500, 140, 32, if x == 84 { INK } else { BLUE });
                    c.label(x+12, 508, 116, 0xffffff, caption.as_bytes());
                }
            }
        });
        graphics::present_rect(0, 0, graphics::width() as i32, graphics::height() as i32);
        graphics::pointer(self.cursor.0, self.cursor.1);
    }
}

fn model_name(bytes: &[u8; 40]) -> &str {
    core::str::from_utf8(bytes).unwrap_or("Disk").trim()
}

fn start_screen() -> Result<(), &'static str> {
    if let Some((width,height))=crate::display::firmware_mode() {
        graphics::start_size(width, height)
    } else {
        graphics::start()
    }
}

pub(crate) fn choose_installer() -> bool {
    let graphical = start_screen().is_ok();
    if graphical && !crate::mouse::enabled() { crate::mouse::init(); }
    let width = graphics::width() as i32;
    let height = graphics::height() as i32;
    let (x, y) = ((width - 560) / 2, (height - 300) / 2);
    let mut cursor = (width / 2, height / 2);
    let mut buttons = crate::mouse::discard();
    let mut installer = false;
    let mut redraw = true;
    if !graphical { crate::println!("Xinyi USB: D for Live desktop, I for installer. Enter opens the desktop."); }
    crate::debug::write_str("Boot media: startup menu ready\n");
    let choice = loop {
        if graphical && redraw {
            graphics::paint(|c| {
                c.rect(0, 0, width, height, 0x20374d);
                c.rect(x, y, 560, 300, 0xf1f5f9);
                c.rect(x, y, 560, 58, BLUE);
                c.label(x + 32, y + 20, 496, 0xffffff, b"Start Xinyi");
                for (index, (title, description)) in [
                    (&b"Live desktop (D)"[..], &b"Try Xinyi. Session files are temporary."[..]),
                    (&b"Installer (I)"[..], &b"Install Xinyi or maintain a UEFI installation."[..]),
                ].into_iter().enumerate() {
                    let top = y + 82 + index as i32 * 78;
                    let selected = installer == (index == 1);
                    let text = if selected { 0xffffff } else { INK };
                    c.rect(x + 24, top, 512, 64, if selected { BLUE } else { 0xe1e9ef });
                    c.label(x + 40, top + 10, 480, text, title);
                    c.label(x + 40, top + 33, 480, text, description);
                }
                c.label(x + 32, y + 257, 496, INK, b"Use the arrow keys and Enter, or click an option.");
            });
            graphics::present_rect(0, 0, width, height);
            graphics::pointer(cursor.0, cursor.1);
        }
        redraw = false;
        match crate::keyboard::poll_key() {
            Some(Key::Char('d' | 'D' | '\x1b')) => break false,
            Some(Key::Char('i' | 'I')) => break true,
            Some(Key::Char('\n')) => break installer,
            Some(Key::ArrowUp | Key::ArrowDown) if graphical => {
                installer = !installer;
                redraw = true;
            }
            _ => (),
        }
        if graphical {
            if let Some(event) = crate::mouse::poll() {
                let old = cursor;
                cursor = ((old.0 + i32::from(event.dx)).clamp(0, width - 1),
                    (old.1 + i32::from(event.dy)).clamp(0, height - 1));
                graphics::move_pointer(old, cursor);
                let clicked = !event.lost && event.buttons & 1 != 0 && buttons & 1 == 0;
                buttons = event.buttons;
                if clicked && (x + 24..x + 536).contains(&cursor.0) {
                    if (y + 82..y + 146).contains(&cursor.1) { break false; }
                    if (y + 160..y + 224).contains(&cursor.1) { break true; }
                }
            }
        }
        if !redraw { crate::idle::wait_for_pointer(); }
    };
    drain_input(&mut buttons);
    if graphical { graphics::restore(); }
    choice
}

pub(crate) fn run() {
    if graphics::active() || !(diskfs::boot_selected() || diskfs::boot_menu()) || !diskfs::is_mounted() {
        crate::println!("Start setup from the physical console with the boot media mounted as drive 0.");
        return;
    }
    if diskfs::directory_exists("/APPS").is_err() {
        crate::println!("Setup requires installation media with bundled apps.");
        return;
    }
    if let Err(message) = start_screen() {
        crate::println!("{}", message);
        return;
    }
    let drives = diskfs::installer_drives();
    let mut numbers = [0; 16];
    let mut count = 0;
    for (index, drive) in drives.iter().enumerate() {
        if drive.is_some() {
            numbers[count] = index;
            count += 1;
        }
    }
    let mut wizard = Wizard { drives, numbers, count, selected: 0, page: Page::Drives, partitions: [None; 128], partition: 0, fresh_gpt: installer::has_efi_loader() && installer::can_create_gpt_ids(), cursor: (400, 300) };
    if !crate::mouse::enabled() { crate::mouse::init(); }
    let mut buttons = crate::mouse::discard();
    wizard.render();
    crate::debug::write_fmt(format_args!("Setup: drive selection ready ({} eligible)\n", count));
    loop {
        let mut key = crate::keyboard::poll_key();
        if let Some(event) = crate::mouse::poll() {
            let old = wizard.cursor;
            wizard.cursor = ((old.0 + i32::from(event.dx)).clamp(0, 799), (old.1 + i32::from(event.dy)).clamp(0, 599));
            graphics::move_pointer(old, wizard.cursor);
            let (x, y) = wizard.cursor;
            if !event.lost && event.buttons & 1 != 0 && buttons & 1 == 0 {
                if (500..532).contains(&y) {
                    if (84..224).contains(&x) { key = Some(Key::Char('\x1b')); }
                    if (330..470).contains(&x) {
                        if matches!(wizard.page, Page::Partitions) && wizard.fresh_gpt { key = Some(Key::Char('e')); }
                        if matches!(wizard.page, Page::Maintenance(_, options) if options.rollback) { key = Some(Key::Char('r')); }
                        if matches!(wizard.page, Page::BootMode | Page::LegacyFs) { key = Some(Key::Char('b')); }
                    }
                    if (576..716).contains(&x) { key = Some(Key::Char(if matches!(wizard.page, Page::Review(_) | Page::PartitionReview(_, true) | Page::FreshGpt(_) | Page::KernelReview(..)) { 'i' } else { '\n' })); }
                } else if matches!(wizard.page, Page::Partitions) && (80..720).contains(&x) && (181..429).contains(&y) {
                    let row = wizard.partition / ROWS * ROWS + ((y-181)/31) as usize;
                    if row < wizard.partitions.iter().flatten().count() {
                        wizard.partition = row;
                        wizard.render();
                    }
                } else if matches!(wizard.page, Page::Drives) && (80..720).contains(&x) && (181..445).contains(&y) {
                    let row = wizard.selected / ROWS * ROWS + ((y-181)/33) as usize;
                    if row < wizard.count {
                        wizard.selected = row;
                        wizard.render();
                    }
                }
            }
            buttons = event.buttons;
        }
        match (wizard.page, key) {
            (Page::Drives | Page::Done, Some(Key::Char('\x1b'))) => break,
            (Page::Review(_) | Page::Failed(_), Some(Key::Char('\x1b'))) => {
                let back = if matches!(wizard.page, Page::Review(_)) { Page::LegacyFs } else { Page::Drives };
                installer::cancel();
                wizard.page = match diskfs::use_drive(0, true) {
                    Ok(()) => back,
                    Err(_) => break,
                };
            }
            (Page::Partitions, Some(Key::Char('\x1b'))) => wizard.page = Page::BootMode,
            (Page::Partitions, Some(Key::ArrowUp)) => wizard.partition = wizard.partition.saturating_sub(1),
            (Page::Partitions, Some(Key::ArrowDown)) if wizard.partition + 1 < wizard.partitions.iter().flatten().count() => wizard.partition += 1,
            (Page::PartitionReview(..) | Page::PartitionFailed, Some(Key::Char('\x1b'))) => wizard.page = Page::Partitions,
            (Page::Maintenance(..), Some(Key::Char('\x1b'))) => wizard.page = Page::Partitions,
            (Page::Maintenance(plan, options), Some(Key::Char('\n'))) if options.update => {
                wizard.page = Page::KernelReview(plan, false);
                crate::debug::write_str("Setup: kernel update review ready\n");
            }
            (Page::Maintenance(plan, options), Some(Key::Char('r' | 'R'))) if options.rollback => {
                wizard.page = Page::KernelReview(plan, true);
                crate::debug::write_str("Setup: kernel rollback review ready\n");
            }
            (Page::KernelReview(..), Some(Key::Char('\x1b'))) => wizard.review_partition(),
            (Page::KernelReview(plan, rollback), Some(Key::Char('i' | 'I'))) => {
                let drive = wizard.numbers[wizard.selected] + 1;
                wizard.page = match diskfs::with_setup_writes(|| installer::change_kernel(drive, plan, rollback, |done, total| {
                    wizard.page = Page::Installing(done, total);
                    wizard.render();
                })) {
                    Ok(()) => {
                        crate::debug::write_str("Setup: kernel maintenance complete\n");
                        Page::Done
                    }
                    Err(error) => {
                        crate::debug::write_fmt(format_args!("Setup: kernel maintenance failed: {}\n", error.message()));
                        Page::Failed(error.message())
                    }
                };
                drain_input(&mut buttons);
            }
            (Page::Partitions, Some(Key::Char('\n'))) => wizard.review_partition(),
            (Page::Partitions, Some(Key::Char('e' | 'E'))) if wizard.fresh_gpt => wizard.review_fresh_gpt(),
            (Page::Drives, Some(Key::ArrowUp)) => wizard.selected = wizard.selected.saturating_sub(1),
            (Page::Drives, Some(Key::ArrowDown)) if wizard.selected + 1 < wizard.count => wizard.selected += 1,
            (Page::Drives, Some(Key::Char('\n'))) if wizard.count > 0 => {
                wizard.partitions = [None; 128];
                wizard.page = Page::BootMode;
                crate::debug::write_str("Setup: boot method ready\n");
            }
            (Page::BootMode, Some(Key::Char('\x1b'))) => wizard.page = Page::Drives,
            (Page::BootMode, Some(Key::Char('b' | 'B'))) => {
                wizard.page = Page::LegacyFs;
                crate::debug::write_str("Setup: Legacy BIOS filesystem ready\n");
            }
            (Page::LegacyFs, Some(Key::Char('\x1b'))) => wizard.page = Page::BootMode,
            (Page::LegacyFs, Some(Key::Char('b' | 'B'))) => {
                wizard.prepare(FileSystem::Fat16);
                drain_input(&mut buttons);
            }
            (Page::LegacyFs, Some(Key::Char('f' | 'F' | '\n'))) => {
                wizard.prepare(FileSystem::Fat32);
                drain_input(&mut buttons);
            }
            (Page::BootMode, Some(Key::Char('u' | 'U' | '\n'))) => {
                wizard.choose_uefi();
                drain_input(&mut buttons);
            }
            (Page::FreshGpt(_), Some(Key::Char('\x1b'))) => {
                wizard.page = if wizard.partitions.iter().any(Option::is_some) { Page::Partitions } else { Page::BootMode };
            }
            (Page::FreshGpt(layout), Some(Key::Char('i' | 'I'))) => {
                let drive = wizard.numbers[wizard.selected] + 1;
                wizard.page = match diskfs::with_setup_writes(|| installer::install_fresh_gpt(drive, layout, |done, total| {
                    wizard.page = Page::Installing(done, total);
                    wizard.render();
                })) {
                    Ok(()) => {
                        crate::debug::write_str("Setup: GPT installation complete\n");
                        Page::Done
                    }
                    Err(error) => {
                        crate::debug::write_fmt(format_args!("Setup: GPT installation failed: {}\n", error.message()));
                        Page::Failed(error.message())
                    }
                };
                drain_input(&mut buttons);
            }
            (Page::PartitionReview(plan, true), Some(Key::Char('i' | 'I'))) => {
                let drive = wizard.numbers[wizard.selected] + 1;
                wizard.page = match diskfs::with_setup_writes(|| installer::install_partition(drive, plan, |done, total| {
                    wizard.page = Page::Installing(done, total);
                    wizard.render();
                })) {
                    Ok(()) => {
                        crate::debug::write_str("Setup: GPT installation complete\n");
                        Page::Done
                    }
                    Err(error) => {
                        crate::debug::write_fmt(format_args!("Setup: GPT installation failed: {}\n", error.message()));
                        Page::Failed(error.message())
                    }
                };
                drain_input(&mut buttons);
            }
            // A different key or the explicit button confirms the destructive step.
            (Page::Review(_), Some(Key::Char('i' | 'I'))) => {
                wizard.page = match diskfs::with_setup_writes(|| installer::confirm_with_progress(|done, total| {
                    wizard.page = Page::Installing(done, total);
                    wizard.render();
                })) {
                    Ok(()) => {
                        crate::debug::write_str("Setup: installation complete\n");
                        Page::Done
                    }
                    Err(error) => {
                        crate::debug::write_fmt(format_args!("Setup: Legacy BIOS installation failed: {}\n", error.message()));
                        Page::Failed(error.message())
                    }
                };
                drain_input(&mut buttons);
            }
            (Page::Done, Some(Key::Char('\n'))) => {
                if !crate::power::restart() { wizard.page = Page::Failed("Reset failed. Remove the installation media and restart manually."); }
            }
            _ => (),
        }
        if key.is_some() { wizard.render(); }
        crate::idle::wait_for_pointer();
    }
    installer::cancel();
    graphics::restore();
    let _ = diskfs::use_drive(0, true);
}

fn drain_input(buttons: &mut u8) {
    while crate::keyboard::queued_scancodes() != 0 { let _ = crate::keyboard::poll_key(); }
    *buttons = crate::mouse::discard();
}
