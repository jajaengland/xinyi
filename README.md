# Xinyi

[Download Xinyi 0.2.0](https://github.com/jajaengland/xinyi/releases/tag/v0.2.0) | [Release notes and boot instructions](RELEASE_NOTES_0.2.0.md)

Xinyi maintains two separate builds for the long term. The 32-bit i686 build runs the desktop and applications and will continue receiving features and fixes. The native 64-bit x86-64 UEFI build currently provides an early diagnostic console.

Xinyi is an experimental x86 operating system written in Rust and x86 assembly. It includes a text shell, a small multitasking desktop, FAT16 storage and protected filesystem applications.

> **Xinyi is a vibe-coded OS.** Much of the code was written with AI coding tools, guided and tested by the project maintainer. It is an experimental hobby project.

Xinyi can browse FAT32 volumes and create, save, rename, move, or delete regular 8.3 files on supported disks. Entries with long names can be opened through their short aliases. Folder mutations, recursive transfers, and streamed writes are currently FAT16-only. Use `disks` and `use NUMBER` to mount a FAT32 volume, then open Files. This supports whole-disk FAT32 and primary MBR FAT32 partitions with 512-byte sectors and 8.3 names (including aliases for long names). On GPT disks, Xinyi can open the first compatible FAT32 Basic Data partition in read-only mode after validating the primary header and partition table. The EFI System Partition is skipped.

Files shows additional supported IDE and SATA disks under `/VOLUMES/DRIVEn` while keeping the system volume mounted. Additional IDE and SATA disks can expose multiple supported partitions as separate read-only drives. The existing first volume keeps its `DRIVEn` path, and further volumes use names such as `D02P02` in the shell. Files assigns drive letters to these volumes in order. An installed system keeps its active partition at A: and lists supported data partitions on the same disk next, read-only. Those volumes have internal paths such as `/VOLUMES/SYSP02`. EFI System Partitions are skipped. On UEFI or direct kernel boots, the desktop automatically mounts supported partitions from up to two directly attached USB disks on one xHCI controller, read-only. It supports primary MBR FAT16/FAT32 partitions, up to eight GPT FAT32 Basic Data partitions, or a whole-device FAT volume. The shell paths are `/VOLUMES/USB`, `/VOLUMES/USB2`, and so on. Ejecting a disk removes all its partitions together. In Files, the Drives sidebar shows A: for the system volume and assigns B: onward in order to other mounted volumes, including USB storage. Attached USB volumes keep their letters when another USB disk is removed. Each drive has its own root and a drive-letter address. Switch drives in the sidebar. Click an entry to open it, or Tab to Drives and use the arrow keys and Enter. To eject every USB disk, open Apps and select **Eject USB**. To eject only one USB disk, use a partition's drive letter in the physical shell, for example `usb eject C:`. Wait for the menu to confirm ejection before unplugging. If a file operation is still running, finish it and try again. Reinserting the drive makes it eligible for automatic mounting again. The physical shell also supports manual mounting with `usb mount`. The driver supports directly attached xHCI Bulk-Only storage with 512-byte sectors and FAT16 or FAT32. Use `usb unmount` to detach all USB disks and `usb probe` for diagnostics.

## Native x64 preview

The 32 MiB x64 disk boots a standalone diagnostic kernel in QEMU with x86-64 UEFI firmware. It has a framebuffer console and interrupt-driven PS/2 input. Commands are `help`, `uname`, `memory`, `heap`, `display`, `paging`, `uptime`, `keyboard`, `demo`, `busy`, `tasks`, `clear` and `halt`. Use Left/Right, Home/End, Delete and Backspace to edit a command. Up and Down browse the last 16 commands. Escape clears the line. Use `heap` for allocated bytes and remaining physical frames, and `paging` for protection status. The x64 kernel requires CPU support for non-executable pages (NX). The `keyboard` command shows IRQ1 and dropped scancode counts. Desktop, disk access and application support are still exclusive to i686.

Run `demo` to start two background kernel tasks. Type `tasks` while they run to see both counters and the number of active and finished tasks. They finish after roughly three and six seconds. Run `heap` during and after the demo to watch the stack frames return to the free pool.

Run `busy` for a four-second test with two CPU-bound workers that never yield. Type `tasks` to see their progress and the cumulative timer preemption count. Both workers share the kernel address space.

```powershell
rustup toolchain install nightly-2026-10-08 --profile minimal --target x86_64-unknown-uefi
python tools/build_x64.py
python tools/x64_qemu.py
```

Run `python tools/x64_qemu.py --memory-mib 512 --high-memory` to place some guest RAM above 4 GiB and verify the active page table root is there. The test checks breakpoint return, a controlled stack guard fault, page permissions, heap allocation, frame reuse, command history, timer progress and two consecutive runs of the cooperative task demo and timer preemption during CPU-bound work. Run `python tools/test_host.py --suite x64_frames x64_heap` for allocator tests.

The image is `target/x64/xinyi-x64.img`. The test boots a snapshot, uses a private copy of firmware variables, and writes `console.png` and `boot.log` beside the image. On systems without the standard Windows QEMU installation, supply `--qemu`, `--firmware` and `--vars` paths for QEMU and a matching pair of x64 EDK II firmware files.

## Build and run the i686 desktop

Requirements: Rust nightly with `rust-src`, Cargo, NASM, Python 3 and `qemu-system-i386` on `PATH`. The build scripts are primarily tested on Windows with MSYS2; some tools include Windows-specific QEMU defaults.

From the repository root:

```powershell
rustup toolchain install nightly-2026-10-08 --profile minimal --component rust-src
python tools/build_kernel.py
python tools/build_release.py
```

The kernel, bundled applications and UEFI loader use Rust nightly-2026-10-08 by default. The build accepts an installed nightly alias with the same compiler commit. Set XINYI_RUST_TOOLCHAIN to override the selection for a toolchain experiment. Install the x86_64-unknown-uefi target on the selected toolchain for UEFI packaging. Host CI uses Rust 1.99.0 and Python 3.14.2. NASM and QEMU come from the host. Their versions are recorded in QEMU CI and can differ between runs.

### Foundation checks

| Command | Coverage |
| --- | --- |
| `python tools/test_host.py` | Rust models, SDK layouts and permission checks. No VM required. |
| `python tools/check_foundation.py` | Host tests, smoke harness, locked kernel build, desktop startup, console fallback, shell and process smoke tests. |
| `python tools/check_foundation.py --integration` | Also creates a private 16 MiB BIOS disk, exercises workspaces, and checks queued and active I/O owner termination under native and firmware IDE. |
| `python tools/build_release.py` | Separate release packaging and broader emulator checks. Updates the local release pointer on success. |

Run these commands from the repository root. The foundation checks use temporary disks and leave the release pointer alone. Host tests now retain logs and JSON while removing their temporary binaries.

The release builder runs QEMU checks and creates a new folder under `target/releases/` containing a bootable `xinyi.img`, the kernel, separate `/APPS` files, usage notes and checksums. `target/latest-release.json` records its location. Run the generated `Launch-Xinyi.cmd` on Windows, or use:

```text
qemu-system-i386 -m 128M -drive file=PATH/TO/xinyi.img,format=raw,if=ide,index=0 -boot c -vga std
```

Use release builds for interactive graphics. A direct kernel boot is useful for diagnostics but does not include the application filesystem:

```text
qemu-system-i386 -kernel target/i686-unknown-none/release/rust-os
```

## Desktop and applications

The Xinyi desktop uses a four-workspace panel inspired by 1990s Unix workstations. Gold marks count windows on each workspace. Up to eight application windows share the four workspaces. The panel switches to two rows on smaller screens when a fifth window opens. Files, shortcuts and wallpaper are shared too.

- Click the terminal icon beside Apps to launch a Terminal.
- Right-click empty wallpaper and toggle **Focus follows mouse** to direct keyboard input to the window under the pointer. Hovering keeps the stacking order. Clicking raises a window. Click-to-focus is the default for each desktop session.
- Click a numbered workspace or press **Ctrl+Alt+Left/Right**. Hold **Shift** as well to take the focused window along.
- **Alt+Tab** cycles through local apps. Click a dimmed task to jump to the workspace numbered on its button.
- Hold **Alt** and drag inside a floating window with the left mouse button to move it.
- Right-click the background for Terminal, Applications, Show/restore desktop and desktop file actions. **Super+D** hides or restores windows on the current workspace only.


Xinyi opens the desktop automatically after startup. Choose Shell with no apps running, or press Escape on an empty desktop with no selection, to reach the physical console. Enter `desktop` to reopen it. If the desktop cannot start, startup falls back to the console.

Apps use one folder per application: `/APPS/NOTEPAD/NOTEPAD.BIN` and `/APPS/NOTEPAD/NOTEPAD.APP`, with any assets alongside them. To install a new app, put its folder on the mounted FAT16 volume (for example `/INBOX/SAMPLE`), select it in Files, choose **Install** or right-click **Install app**, then confirm with **Y**. It appears in Apps immediately on reopening the launcher. To uninstall, select its folder inside `/APPS`, choose **Remove**, and confirm. Running apps must be closed first. Removal deletes the app folder and bundled files; documents elsewhere stay intact. **N** or Escape cancels either prompt.

Bundles use an ASCII app ID of 1–8 letters/digits/underscores beginning with a letter. The folder, executable stem, and manifest stem must match; use either `.BIN` or `.ELF` plus `.APP`. For example, `SAMPLE/SAMPLE.BIN` and `SAMPLE/SAMPLE.APP`. Installation validates metadata and executable format, preserves the source, and refuses an existing installation. Updates can stage a newer version while retaining the previous bundle for rollback. Only trusted programs may install, update, roll back or remove apps. The physical shell also supports `app install /INBOX/SAMPLE` and `app remove /APPS/SAMPLE`.

The current limits are 64 launcher apps, 64 entries per app tree, 1 MiB per file, 8 MiB total bundle data, and eight path components. Installation uses a reserved `/APPS/_STAGE` folder and publishes the final name only after copying succeeds. Removal first renames the app to `/APPS/_TRASH`. After an interrupted operation these reserved folders stay hidden from Apps and are preserved for manual recovery; a later operation refuses to overwrite them. This first version installs from the currently mounted volume; it does not download apps or access a second USB volume.

The panel includes Apps, a Terminal launcher, running tasks, a workspace switcher, volume, clock and Shell. When multiple instances of an app are open, each button shows its process ID. Press **Ctrl+Shift+Esc** to match that number to a row in Monitor. The Root desktop icon opens Files. Apps opens a searchable two-column launcher with code-drawn icons and short descriptions. Type part of an app name, use arrows/Home/End, and press Enter. Escape dismisses the launcher without reaching an app underneath. Sound popup changes are immediate; Settings Save or `sounds save` keeps them on disk. Desktop shortcuts respond only where another window is not covering them.

Type `desktop` at the shell. Apps discovers installed app folders in `/APPS`, as well as legacy loose `.BIN` and `.ELF` files. Up to eight root windows can run together within a twelve-process limit that includes their text children.

App titles, descriptions, icon choices and restrictive access profiles come from sibling `/APPS/NAME/NAME.APP` manifests, documented in [programs/manifests/README.md](programs/manifests/README.md). Missing manifests retain filename/generic-icon discovery; invalid present manifests refuse execution. Files resolves TXT/LOG/MD/CFG/INI/CSV/APP and extensionless documents to Notepad, WAV to Player, and DAT/RAW/HEX to Viewer. Unknown types report no handler; conflicting handlers report ambiguity. BIN/ELF opening keeps the explicit executable path through Terminal. The whole-system installer preserves app folders, manifests, and assets.

- **Files:** browse folders, open documents in Notepad, run programs through Terminal, create folders and confirm recycling. F5 refreshes; PageUp/PageDown changes pages. Click empty space to clear selection; arrow keys select an item again. F2 renames a file or unused folder. Ctrl+click toggles items; Shift+click selects a range; Ctrl+A selects up to 32 items. Right-click for actions. Copy/Move (Ctrl+C/X) shares the selection across Files windows, even after closing the source window; open a destination and Paste (Ctrl+V). Folders transfer recursively. Existing names offer Paste as rather than overwrite. Delete/Recycle moves selected files or folders to Recycle Bin after confirmation.
- **Settings:** choose desktop and active title-bar colours. Apply changes the current session; Save writes `/GUI.CFG` on the mounted drive for the next boot.
- **Notepad:** edit ASCII documents up to 64 KiB, with scrolling, four undo steps and unsaved-change prompts. Drag or Shift+arrows selects text; Ctrl+A/C/X/V selects all, copies, cuts and pastes. Ctrl+S saves, Ctrl+Shift+S opens Save As, Ctrl+O opens a file, Ctrl+N starts a new document, Ctrl+Z/Y undoes/redoes and Ctrl+Q quits. Open/Save As browses folders without changing the working directory. Use Drives or Alt+D to switch volumes in the shared Open and Save dialogs. Save As keeps the filename when you switch drives and requires a writable destination. Ctrl+F opens Find. Enter or F3 moves to the next match, Shift+F3 moves back, and Escape closes Find. Search ignores ASCII letter case and wraps at the ends of the document. Ctrl+H opens Replace. Type the search text, press Tab, and enter the replacement. Enter replaces one match and Ctrl+Enter replaces all. Close the bar with Escape to return to editing. Ctrl+Z undoes Replace All in one step.
- **Terminal:** uses the same shell as the physical console. Text apps launched from Apps automatically get a terminal window. Drag to select output. Ctrl+C copies the selection or interrupts a program when no text is selected. Ctrl+Shift+C and Ctrl+Insert also copy; Ctrl+V, Ctrl+Shift+V, and Shift+Insert paste. Drag the right-hand scrollbar, click its arrows/track, or use Shift+PageUp/PageDown for up to 64 rows of scrollback. The text area retains all 80 columns.
- **EDIT:** text-mode file editor, also usable inside Terminal. Ctrl+S saves; Ctrl+Q quits.
- **Snake / Tetris:** text games with pause/restart; Escape quits. Snake beeps when food is collected.
- **Counter / Hello:** small application and scheduling examples.
- **MEMDEMO:** an ELF application demonstrating writable globals, zeroed BSS, and heap-backed Rust `Vec`/`Box`. Run it from Apps or with `run memdemo`.

Use the maximize/restore title-bar button or double-click the title bar in Files, Notepad and Terminal. Maximized frames fill the work area above the taskbar, respect app layout limits and restore their previous size/position. Minimize and taskbar restore preserve maximized state.

Open **Applications** from Apps (search `appmgr`) to inspect up to 64 installed bundles, their versions and access profiles. Launch opens the selected app; Open folder shows its bundle in Files. Remove requires confirmation and refuses running apps or the manager itself. Install and Update accept an absolute source bundle folder outside /APPS or an offline `.XAP` package, then show its version and access before confirmation. Build a package with `python tools/package_app.py BUNDLE_FOLDER --output APP.XAP`; see [offline package limits and recovery](APP_PACKAGES.md). Restore rolls back the retained update backup; Discard backup keeps the current version and permanently removes the backup. Only one update backup is retained per drive. Operations show a working message while the kernel validates and copies files. Arrow/Home/End and Page Up/Down navigate; Enter launches, Delete reviews removal and F5 refreshes. Defaults (or Ctrl+D) chooses the selected app for an extension such as TXT; use - for extensionless files. The app must declare that type in its manifest. Reset type restores automatic matching. Preferences are saved per drive in /DEFAULTS.CFG; missing or incompatible preferred apps require choosing or resetting the default. Permissions (Ctrl+P) saves a read-only, media or isolated restriction for the selected bundle; Declared removes that saved restriction. Close and reopen the app to apply changes. These controls reduce service access and do not provide a complete sandbox.

The optional [7-Zip Terminal app](programs/sevenzip/README.md) lists and tests small `.7z` archives. Build it as an offline `.XAP` package with `tools/build_7zip.py`.

Before installing, updating or removing an app in Files, a review shows its manifest title, version, destination and access profile. Install/update metadata is reread before confirmation; changed metadata requires a fresh review. The kernel independently validates the bundle and enforces version/access restrictions. Removal can proceed when metadata is missing, so broken bundles remain removable. These profiles limit OS services and are not a complete security sandbox.

Files has a primary toolbar, Back/Forward/Places navigation and an editable address field. Click it or press Ctrl+L, then type or paste a folder path and press Enter. Escape cancels. Alt+Up opens the parent folder, and Ctrl+Shift+N creates a folder. Use More (or right-click) for Rename, Copy, Move, Paste, Recycle, Properties and app install/remove/update. Previous/Next below the list and PgUp/PgDn browse pages. Disabled navigation controls are dimmed.

Drag the lower-right grip to resize Files or Notepad; Notepad reflows text and Files shows more rows. Terminal expands its background and right-edge scrollbar horizontally and grows vertically to display up to 32 rows when maximised, while preserving the 80-column text-program layout. Apps that do not opt in remain fixed-size.

Closing an app shifts the remaining taskbar buttons left; new apps append on the right.

Use **Alt+Tab** to cycle apps in taskbar order and **Shift+Alt+Tab** to cycle backwards, including minimized apps. **Alt+F4** requests a normal close so editors can prompt to save. **Super+E** opens Files at the system root. **Super+D** shows the desktop; press it again to restore the windows it hid. **Super+Left/Right** snaps the active resizable window when it fits. **Super+Up** maximises and **Super+Down** restores. On the desktop, **F1** opens the searchable shortcut reference. **Ctrl+Shift+Esc** opens Monitor. Select a process, press Delete, then confirm with Y. **Print Screen** saves a BMP at the root of the system volume, downscaled to fit the image viewer when needed. Tap **Super** or press **Ctrl+Esc** to open Apps; use arrows, Home/End and Enter to launch, or Escape to cancel.

During desktop file operations, the working app's window title shows `I/O` and a completed block-operation count. Other apps remain usable. Ctrl+Alt+K waits for an active filesystem operation to finish before reclaiming that process. Terminal typing and non-disk commands remain live; submitted filesystem commands wait for the worker.

Drag normal title bars to move windows, including partly off-screen. The bottom taskbar remains accessible. The **_** button minimizes without closing or pausing the program; its taskbar button restores it into view. Ctrl+Alt+K stops the focused app. Close running apps before selecting Shell to return to the console.

Files headings sort the whole folder by Name, Type (extension), or Bytes; click again to reverse. Folders stay together at the top. Drag the header dividers to resize columns. Back/Forward (Alt+Left/Right) keeps eight locations for this window. Right-click Properties or Alt+Enter shows a selected item's name, location and file size; folder sizes are not calculated. The current path appears above the status line. Sorting uses the app's bounded heap and falls back to disk order if it cannot build the full listing; Ctrl+0 also restores disk order. These view choices are per-window and are not saved.

Use View to cycle Details, Compact and Icons, or press Ctrl+1/2/3 directly. Arrow keys follow the current grid; selection, paging, sorting, copying and folder drops work in every view. Places (Ctrl+B) opens up to eight favourite folders. Ctrl+D in a folder adds/removes it; favourites persist in `/FAVS.CFG` on the current drive. Invalid favourites files are preserved. Copy/Move shows the current item, completed/total item counts and an item-count bar; the window title continues to show disk I/O activity during a long file or folder operation. This is item progress, not a byte percentage.

Apps shows 16 cards per page, up to 64 apps. Prev/Next or Page Up/Page Down changes pages; arrows and Home/End keep the selected card visible. Search covers the full catalogue and resets to the first page. Manifest versions appear on cards. A manifest may include `version=1` (a positive 32-bit integer); older manifests without it remain readable as version zero. Standard bundled apps now use version 1.

For an update, place the new bundle outside `/APPS`, select it in Files, right-click **Update app**, and confirm Y; N cancels. The shell equivalent is `app update /INBOX/ID`. The incoming version must be higher and its access profile must not grant more capabilities. Running apps and busy folders are refused. Metadata, image and assets are staged and checked before the current folder is renamed. Documents outside the app bundle stay untouched; bundled assets are replaced together with the executable.

The old bundle remains in `/APPS/_BACKUP`, bound to its ID by `/APPS/_UPD.ID`. After testing, close the app and use `app finalize /APPS/ID` to discard that backup, or `app rollback /APPS/ID` to restore it. Only one update backup is retained at a time; finish or roll it back before updating another app. Rollback validates the old executable and can restore a missing publication. Reserved recovery folders/records are not overwritten. This is not a filesystem journal: power loss or device failure between renames can leave `_STAGE`, `_BACKUP` and the ID record for explicit recovery. Whole-system installer staging still shares the existing 64-entry tree bound; launcher capacity does not expand that separate limit.

Image viewer opens BMP documents from Files, desktop icons, Ctrl+O or a file drop. Open Image viewer from Apps for a built-in procedural sample. F selects fit-to-window (without upscaling); 1 selects actual size and arrow keys pan. The window supports maximise/restore. Current support is uncompressed 24-bit BGR and 32-bit BGRX BMP with 40/108/124-byte DIB headers, either row orientation, dimensions up to 2048 per side and files up to 768 KiB. Alpha, palettes, RLE/bitfield compression, PNG, JPEG, GIF and colour-profile conversion are not implemented. Parsing runs inside the read-only app; the kernel only copies bounded RGB tiles into its owned window. `tools/make_image_sample.py` regenerates the included sample with no external assets or dependencies.

## Shell and storage

Run `volumes` to list the same mounted drive letters shown in Files. Use
`cd A:`, `ls B:`, or `cat B:/DOCS/HELLO.TXT` with the appropriate letter.
Drive-qualified paths start at that drive's root. Plain relative paths use
the current directory. Shell prompts and `pwd` still show canonical paths
such as `/VOLUMES/USB/DOCS`.

Use `script REPORT.TXT` in Terminal or the physical shell to run a saved
inspection routine. Create a UTF-8 text file up to 1024 bytes in Notepad
with one command per line. Blank lines and lines starting with `#` are ignored.
Scripts support `echo`, `pwd`, `ls`, `cat`, `version`, `uname`, `date`,
`uptime`, and `ps`. Paths are relative to the shell's current folder.
The shell validates every command before running the first one. File
errors appear in the usual output, and subsequent commands still run.

`help` lists commands. Common commands include:

Inside a desktop Terminal, `ps` lists live desktop processes with PID, name,
scheduler state and allocated private memory in KiB (including the kernel stack
and page tables, excluding GUI/PTY buffers). `kill PID` forcibly stops that
process; unsaved application changes are lost. Closing a Terminal also stops its
attached text program. On the physical console these commands retain their
diagnostic task-record behavior.

| Purpose | Commands |
| --- | --- |
| Browse | `pwd`, `ls [PATH]`, `cd PATH`, `mkdir PATH`, `rmdir PATH` |
| Text files | `touch FILE`, `cat FILE`, `write FILE TEXT`, `delete FILE` |
| Applications | `apps`, `run NAME [ARGS]`, `edit [FILE]`, `notepad [FILE]`, `terminal`, `settings`, `run viewer [FILE]` |
| Drives | `disks`, `use NUMBER`, `mount`, `unmount` |
| Recovery | `fsck`, `fsck repair-orphans`, `fsck confirm` |
| System | `version`, `uptime`, `date`, `reboot`, `shutdown` |

The system mounts its boot filesystem automatically. BIOS boot-drive access supports boot USB media; native disks use ATA/IDE PIO or SATA/AHCI with 512-byte logical sectors. BIOS boot media appears as drive 0, with native IDE and SATA targets numbered separately. Use `disks` before selecting a target.

`install NUMBER` previews a bootable installation onto a supported IDE or SATA destination and stages `/APPS` from the mounted source. Only `install confirm` immediately after the preview applies it. Compatible FAT16 layouts can be preserved; incompatible layouts are replaced after confirmation. `format` previews a whole-disk quick format; `format confirm` applies it and removes existing partitions and bootability. **Both operations can destroy data: inspect the target and preview carefully.**

The combined USB opens a startup menu in Legacy BIOS and x64 UEFI. Choose **Live desktop** for a temporary RAM session or **Installer** to open the graphical wizard. After you choose UEFI, the wizard checks for an existing Xinyi installation on the selected disk and opens its maintenance page when it finds an unambiguous match. The page offers **Review update** or **Review rollback** when those operations are available. Review the destination before confirming any operation.

`run --read-only APP [ARGS]` allows reads from the mounted volume but denies file mutations, child launches, shared clipboard access, changing desktop colours and terminal-control services that can execute shell commands. `run --isolated APP [ARGS]` also denies file reads/listing. These modes work from the console and Terminal. Viewer uses read-only access automatically; its title shows `[RO]`. `ps` reports access profiles. BigDemo uses isolated access automatically. Player uses a media profile that allows reading and PCM playback. Other unflagged applications retain trusted access for compatibility, so choose a restricted mode for unfamiliar programs. Read-only access covers the entire mounted volume, not just a selected file. These initial profiles do not provide resource quotas or protection from kernel bugs.

`fsck` checks the selected FAT16 volume from the physical console without writing or flushing disk sectors. It reports mirror differences, broken/cyclic/shared chains, file-size errors and lost allocations. A damaged mounted volume is detached to RAM. Close the desktop before scanning. To reclaim lost clusters, run `unmount`, then `fsck repair-orphans` to inspect the target and preview, followed immediately by `fsck confirm`. Any intervening command cancels confirmation. Cleanup discards data in unreferenced clusters; it refuses incomplete scans, live-chain damage and ambiguous mirrors. It preserves live file pointers, directories, boot sectors and bad-cluster markers.

`shutdown` flushes the selected disk before attempting ACPI soft-off. From the desktop terminal, save your work and use `shutdown confirm` to close the running applications. If power-off is unsupported, Xinyi restores text mode, reports that it is safe to turn off the computer, and halts. Flush failures cancel shutdown.

## Monitor

Open **Apps > Monitor** or press **Ctrl+Shift+Esc** to launch it or bring it forward. Monitor is a bundled desktop application. It needs one free window slot on first launch. You can resize, maximise or minimise it like other apps.

The graphs show up to 60 seconds of CPU activity, RAM in use and combined disk reads and writes. Press **Space** or click **Pause** to freeze the view. Sampling continues in the background. The A: bar shows allocated space. Scanning a large FAT can take time. The scan yields to application disk requests and refreshes 15 seconds after completion.

Click a column heading to sort. Select a row with the mouse or arrow keys to see private memory and window buffers separately. The read and write columns count cumulative logical traffic through the desktop disk worker, including metadata and cache hits. Reading the same file twice can count twice. **Delete** or **End process** asks for confirmation. **Y** ends the selected PID and **Escape** cancels. Ending an app can discard unsaved work.

For an idle reading, leave the desktop alone with all apps closed for 15 seconds, then open Monitor. The footer averages up to ten recent quiet samples in the last minute. It excludes periods with user input, running applications, disk worker activity or an active Monitor scan request. The live graphs include Monitor itself. CPU measures guest activity and RAM includes kernel reservations.

## USB images

Build the combined image with a release kernel built using `python tools/build_kernel.py --live` and its application package directory.

```powershell
python tools/build_live_usb.py --combined --kernel KERNEL --package PACKAGE --output xinyi-live-installer-usb.img
```

Flash the image in raw/DD mode and choose the USB entry in the firmware boot menu. Live session changes disappear on reboot.

The legacy release packaging command is still available.

```powershell
python tools/build_usb.py
```

This packages and tests the latest verified release. `target/latest-usb.json` records the raw image and checksum. Flash the image in raw/DD mode, then boot in legacy BIOS mode. Flashing replaces the selected USB drive's contents.

Legacy boot media can use BIOS disk services. Use Eject USB for removable storage mounted through the native xHCI driver. Firmware writes are read back, but there is no portable firmware cache-flush guarantee.

## Current limits

- Legacy BIOS and x64 UEFI boot, with native SATA/AHCI on supported controllers. Automatic USB mounting is limited to supported xHCI mass storage and is read-only.
- FAT16 volumes below 2 GiB, ASCII 8.3 names and paths up to eight components.
- Positional file APIs support 1 MiB files in chunks up to 16 KiB. The Viewer app displays hex/ASCII pages without loading the whole file. Copy-on-write range edits require free space for the complete replacement and become slower as files grow. Existing recursive copy/move remains limited to 64 KiB per file.
- Notepad documents: 64 KiB of ASCII text, with a scrollbar and four undo steps. Shell text commands, EDIT and the shared clipboard retain their 1024-byte limit. ELF executable files: 1 MiB; flat binaries: 64 KiB.
- Flat binaries remain supported. Static ELF32/i386 apps can use writable data/BSS (up to a 1 MiB image span) and a private heap capped at 1 MiB. ELF files can be up to 1 MiB; flat binaries retain their 64 KiB cap. No dynamic linking, TLS, user threads or Linux ABI compatibility.
- Bounded opt-in window resizing, shared GUI controls and selectable desktop resolutions up to 1920x1080; 100%, 125% and 150% desktop scaling; no GPU acceleration.
- Desktop app file calls are queued and yield between completed disk blocks; other apps keep running during saves and copies. Desktop executable reads share the yielding worker; individual firmware/controller calls and kernel shell file commands still run synchronously.
- Folder transfers: up to 256 entries per tree, eight path components and 64 KiB per file. Batch operations stop on failure; completed items and partial destination trees can remain.
- ACPI shutdown supports simple static legacy S5 tables; firmware needing AML methods, hardware-reduced ACPI or unsupported table layouts uses the safe halt fallback.
- No filesystem journal or general power-loss recovery. The checker can reclaim unreferenced clusters and resume interrupted orphan cleanup; it cannot reconstruct broken live files or interrupted installations. This is a learning OS, not a hardened system for important data or untrusted programs.

## Development and tests

Run all native Rust test suites with Rust and Python on PATH (no NASM/QEMU needed):

```text
python tools/test_host.py
python tools/test_host.py --list
python tools/test_host.py --suite user_buffer permission elf program_image
```

The runner compiles for the host with `rustc --test`, runs two suites concurrently by default, and returns nonzero if any compile/test fails or times out. `--jobs` and `--timeout` adjust concurrency and the per-process timeout. Storage includes the folder, fsck, stream and stream-fault modules; selecting one of those names runs the complete storage suite. Each run gets a fresh `target/host-tests/run-*` directory containing compiler/test logs and `summary.json` with compiler version, selected suites, timings and results. These are host model/validation tests; they do not replace booted-kernel, QEMU or real-hardware checks. The host-test GitHub Actions workflow runs this same command on Windows 2022 and Ubuntu 24.04 for pushes to main, pull requests and manual dispatch. It pins host Rust 1.99.0 and Python 3.14.2, uses read-only repository permissions, and uploads compiler/test logs plus JSON reports for seven days even when tests fail. Action references are pinned to commit hashes. Kernel builds, QEMU integration and real-hardware checks are not part of this host-only workflow. The first host run passed on both platforms at [6015e6a](https://github.com/jajaengland/xinyi/actions/runs/41190496999).

Automated storage tests use disposable QEMU images. Host storage tests also cut writes and flushes at each operation boundary, including write-through and write-back disk models. `python tools/fsck_qemu.py --disk PATH` verifies scans and recovery on private copies of a bootable image. `python tools/build_release.py` runs the release integration suite. Individual checks include:

```powershell
python tools/smoke.py --kernel target/i686-unknown-none/release/rust-os --qemu qemu-system-i386
python tools/window_lifecycle_qemu.py --disk PATH/TO/xinyi.img --vga cirrus --usb
python tools/maximize_qemu.py --disk PATH/TO/xinyi.img --vga cirrus --usb
python tools/large_files_qemu.py --disk PATH/TO/xinyi.img --vga cirrus --usb
rustc --edition=2021 --test tools/window_tests.rs -o target/window-tests.exe
.\target\window-tests.exe
```

`graphics`, `mouse`, `windowtest` and `multitask` provide interactive diagnostics. Deliberate fault/panic probes are test tools, not normal applications.

- [Architecture](ARCHITECTURE.md)
- [Application SDK](sdk/README.md)
- [Roadmap](TODO.md)


`run bigdemo` (or BIGDEMO in Apps) demonstrates a real larger ELF application with a 128 KiB file-backed palette asset, private initialized data/BSS and a 96 KiB heap. Left/Right changes palette pages. The app runs isolated by default. Builds, foreground/desktop loading, image packaging and installation all accept ELF files up to 1 MiB. The 1 MiB virtual image span, 1 MiB heap and 16 KiB stack limits are separate and unchanged. Desktop image reads yield between completed disk operations and temporarily use a bounded 1 MiB staging buffer; physical-console/bootstrap loading remains synchronous; legacy whole-file APIs and Files copy/move keep their earlier limits.


Desktop app loading, including automatic Terminal wrappers, shares the serialized disk worker with app file requests. Existing windows keep receiving input and drawing while an image is read. Loading messages appear in the Apps launcher; Ctrl+Alt+Esc cancels the active load at a safe read boundary. No process starts until the complete image validates and its source volume, parent and available slots are rechecked. Closing a launching Terminal cancels its pending load. Only one pending Apps-menu request and one pending command request are retained; additional requests report that a launch is already queued. Individual firmware/controller calls still block, and final bounded image/page-table setup is synchronous.


## Shareable QEMU package

Run `python tools/package_qemu.py` to build a fresh BIOS disk image with all standard apps, 1024x768 at 100% UI scale, portable Windows/Unix launchers, instructions and SHA-256 checksums. The ZIP is written under `target/releases`; the latest path is recorded in `target/latest-qemu-package.json`. Recipients need QEMU installed, but no build tools or source checkout. Windows finds QEMU on PATH or in its standard Program Files folder. The package uses SDL mouse capture (click inside; Right Ctrl+G releases), AC97 audio and disabled networking. Unix launchers require SDL support; Windows is the tested host. Packaging runs system integration, payload/app byte checks, filesystem verification and desktop/text fallback checks; this is separate from the full release test matrix.

## Graphics and fonts

The desktop defaults to 800x600. In Terminal or the console, `display` shows the active mode and saved preference. Use `display 1024x768` to save a preference; supported choices are 800x600, 1024x768, 1280x720 and 1280x1024. Close applications, choose Shell and run `desktop`, or reboot, to apply it. `/DISPLAY.CFG` stores the preference. Availability depends on the video hardware; an unavailable higher mode falls back to 800x600. Legacy foreground graphics and diagnostic commands still use 800x600.

Files and Image can expand into the larger desktop. Other applications retain their advertised layout limits with close-fitting maximised frames. Use `uiscale 100`, `uiscale 125` or `uiscale 150` to enlarge fonts and the entire UI together. Save a sufficiently large `display` mode first, then restart the desktop or reboot. For example, `display 1280x1024` followed by `uiscale 125` provides a 1024x819 logical workspace. The choice is stored in `/UISCALE.CFG`; modes with less than 800x600 logical workspace use 100% without losing the saved preference. A graphical display chooser is future work.

Interface labels now use a proportional 16-pixel bitmap face with narrower letters and spaces, tabular digits, pixel-based measurement, word wrapping and clipped ellipsis. Window titles, taskbar entries, Apps labels and shared GUI buttons use it. Kernel and applications share the layout code. Terminal cells, text inputs and Notepad's editing grid retain their fixed 8x16 layout for accurate selection and cursor positioning. The rasterizer clips glyphs once and uses an in-bounds row fast path; framebuffer transfers continue to use the existing bounded span copies.

Open **FONTS** from Apps or `run fonts` to compare fixed/proportional widths, adjust a wrapping box with +/- or Space, and test maximise/restore. The current faces cover printable ASCII. Desktop scaling enlarges both the native UI face and the Terminal bitmap font, together with controls and hit areas. Fractional scaling uses nearest-neighbour bitmap enlargement, so strokes can have uneven pixel widths; vector fonts, anti-aliasing, shaping and Unicode remain future work. Legacy foreground graphics remain at 100%. `tools/scaling_qemu.py` compares scaled framebuffer pixels to the app surface and checks input, cursor repair, maximising, persistence and fallback at 125%/150% on both backends. `tools/text_qemu.py` checks actual foreground/desktop surface pixels, invalid buffers and batches, reflow, maximise/restore and memory reclamation on standard VGA and BIOS VESA.

## Audio

System events use the voice recordings in `sounds/`. Their prepared 16 kHz mono PCM copies in `assets/sounds/` total about 142 KB (down from 1.06 MB), with excess silence trimmed, peaks balanced and short edge fades. Originals are retained; run `python tools/prepare_sounds.py` with ffmpeg available to regenerate them, then rebuild the kernel. No compressed-audio decoder is needed.

Startup/shutdown, errors, confirmation warnings, save/copy completion, empty folders and explicit filesystem mount/unmount events use the matching clips. Information and notifications share `info.wav`. Settings has system sound volume, mute and Test voice controls; Save persists the volume in `/SOUND.CFG`. The same controls are available through `sounds`, `sounds test error`, `sounds test notification`, `sounds volume 60`, `sounds mute`, `sounds unmute` and `sounds save` in Terminal/the console. The volume is separate from Player's. Voices never stack: requests during another voice, within 750 ms of the last accepted event, or while an app owns PCM are dropped. Opening app audio stops any current system voice. There is no deferred chorus after playback ends.

PLAYER in Apps provides actual sampled sound through a compatible Intel ICH AC'97 or Intel HD Audio controller, separate from the PC speaker. Use **dndt.wav** / T for the bundled recording, **Open WAV** / Ctrl+O for a file, Space to restart, S to stop, and +/- for volume. The first player supports uncompressed 8/16-bit mono/stereo PCM WAV at 8-48 kHz, preloaded up to 512 KiB, with nearest-neighbour conversion to 48 kHz stereo. Files load in bounded chunks before playback; this avoids relying on the current range-read speed for continuous streaming. No MP3/OGG decoder or software mixer is included yet.

`run --media APP` grants file-read and PCM playback access without file writes, child launches, clipboard access or shell controls. Player gets this profile automatically. A single process owns the PCM stream; other applications receive a busy result. Closing, faulting or forcibly terminating its owner stops DMA and releases the stream. The kernel copies samples into its own bounded DMA buffers, never pointing the device at process memory. Playback and the desktop run concurrently.

`Launch-Xinyi.cmd` configures QEMU AC97 output and retains PC-speaker sound for Snake/Tetris. Audio input voices are disabled. Run `audio` in Terminal or the console to list PCI audio controllers and their vendor, device and subsystem IDs. HD Audio controllers are identified. To try the experimental HD Audio tone, close open apps and press Escape from the desktop to reach the physical console. Run `audio probe` to see the codec ID and analog routes, then `audio test` to play a quiet half-second tone. Player and system sounds select AC97 first when available, then try a supported Intel HD Audio controller with an analog speaker or line-out route. The QEMU test records real PCM and checks WAV resampling, queue wraparound, ownership and process cleanup. The register implementation follows the [Intel AC'97 controller documentation](https://www.intel.com.br/content/dam/doc/manual/io-controller-hub-7-hd-audio-ac97-manual.pdf).

## Networking

Xinyi now has an initial Ethernet stack: an RTL8139 PCI driver, ARP, IPv4, DHCP with lease renewal/rebinding, and ICMP echo. After explicit enabling, it acquires an address when a supported adapter has a link. The release QEMU launcher has no network adapter by default; developers can attach RTL8139 explicitly for testing.

- `net` shows link, MAC address, DHCP configuration and packet counters.
- `net dhcp` starts a fresh DHCP request after a failed configuration or to reset the lease.
- `ping 10.0.2.2` starts four background pings to QEMU's virtual router. `ping` shows progress/results. Terminal stays usable while other apps run.

For a manual QEMU launch add `-netdev user,id=net0 -device rtl8139,netdev=net0,id=nic0`. There are no host port forwards. The initial driver supports PCI vendor/device `10ec:8139`; it does not support the HP laptop's Wi-Fi or arbitrary modern Ethernet controllers. DNS server addresses are displayed, but hostname lookup, TCP, HTTP/downloads and application socket APIs are future work. Public Internet ping depends on the host/backend; the local QEMU router is the supported test target. See [QEMU networking documentation](https://www.qemu.org/docs/master/system/devices/net.html).

Run `rustc --edition=2021 --test tools/network_tests.rs -o target/network-tests.exe` and the resulting executable for packet/state tests. `python tools/network_qemu.py --kernel PATH --disk PATH` checks QEMU user networking, a private local packet peer, short leases, receive-ring wrapping/recovery, link changes and desktop/Terminal operation. Test images are disposable copies.

Networking is disabled on every boot. The developer-only command `net experimental-enable` enables it for the current boot; `net off` disables it again. These commands are omitted from help/completion and have no Settings control or saved enable flag. Disabled adapters have RX/TX, interrupts and PCI bus mastering off; no DHCP or packet parsing runs until enabled.

## Dragging files

In the desktop, drag selected files or folders between Files windows. A green outline marks a receiving Files window; hovering a folder marks that row. Drop onto a folder to copy into it, or onto empty list space to copy into the displayed directory. Hold Shift to move instead; the pointer badge shows Copy or Move. Ctrl/Shift selection supports multiple items, and dragging a selected row preserves the selection. Escape cancels an active drag. Closing the source also cancels it.

Drops onto unsupported windows or the taskbar do nothing. Same-folder drops are no-ops, existing names offer Paste As instead of overwriting, and moves into a folder's own descendants are refused. The drag payload is independent of Copy/Move/Paste's clipboard. Transfers use the existing serialized filesystem worker, including its volume checks, busy-directory checks and size limits (currently 64 KiB per file for Files copy/move). Batch failures may leave earlier items completed. Wallpaper and desktop folder drops use the Files transfer flow described below; Notepad and Player accept supported document drops.

Drag one file onto Notepad to open it; unsaved edits retain the normal Save/Discard/Cancel prompt. Drag one WAV onto Player to load and play it. Application targets show **Open file** and always leave the source in place, even with Shift held. Folder/multiple-file drops and drops during an existing app dialog are refused.

### Desktop files and folders

The wallpaper shows up to 20 files and folders from `/DESKTOP` on the mounted drive. The Desktop shortcut opens that folder in Files, including items beyond the icon limit. Items persist across boots; icons refresh while the filesystem worker is idle. Click a folder to browse it, or a document to open its associated app. Executables are not automatically run by desktop document opening.

Drag from Files onto exposed wallpaper to copy into `/DESKTOP`, or onto a desktop folder to copy into it. Hold Shift to move. A Files window opens to perform the transfer and handle existing-name prompts; a free application slot is required. Drag desktop icons into Files or compatible document apps using the same rules. Escape cancels an active drag. These gestures do not replace the shared file clipboard. Drag a desktop icon onto exposed wallpaper to rearrange it on the grid. Dropping onto an occupied document cell swaps positions; dropping onto a different folder still transfers into it. Positions save automatically to `/DESK.CFG` on the mounted drive when the desktop is idle, and restore across desktop restarts and reboots. Invalid layout files fall back to automatic placement. A failed save plays the error sound; the session layout remains usable. Right-click an icon for Open, or empty wallpaper for Open Desktop. Both menus offer Reset icon positions, which also updates the saved layout. Escape or an outside click dismisses the menu.

Desktop selection supports Ctrl-click toggles and Shift-click ranges in grid order. Hold Ctrl on the first click to select without opening. Drag any selected icon to transfer the entire selection to Files or an unselected desktop folder; Shift moves. Dragging the group onto wallpaper preserves its relative grid shape, clamps it inside the desktop grid, and relocates other occupied icons into vacated cells. Click empty wallpaper to clear the selection. Open-file apps still accept one regular file only.

Click exposed wallpaper to give the desktop keyboard focus. Arrow keys select nearby icons in the grid; Home/End select the first/last occupied cell. Shift extends the range, Ctrl+arrows moves the selection cursor without replacing selected items, Space toggles the current icon, and Ctrl+A selects all desktop icons. Enter opens a single selected item. Escape clears selection; when no icons are selected and no apps are running, Escape retains the return-to-shell shortcut. Application keys continue to go to the focused application.

Desktop Ctrl+C/Ctrl+X stages the selected icons in the same file clipboard used by Files. Paste in a Files window with Ctrl+V, or focus wallpaper and use Ctrl+V to paste into `/DESKTOP`. Desktop Paste opens Files to perform the transfer and resolve name conflicts; it requires a free app slot. A changed clipboard during loading cancels the queued paste. Icon context menus also offer Copy/Cut, and the wallpaper menu offers Paste. Cut items are only removed after a successful transfer; the clipboard updates as each move completes.

## Recycle Bin

Files now confirms **Recycle** instead of permanent deletion. Open **Recycle Bin** from Apps or the desktop shortcut to select a record and choose Restore (R/Enter, then Y). It restores the original path, refuses an existing name, and keeps the record if the original parent is missing. N/Escape cancels. Refresh and page controls browse the records. Select an item and choose Delete forever (or press Delete) for a separate Y/N confirmation; this cannot be undone. Empty Bin is not implemented yet. The physical shell's `delete` command still deletes permanently.

Records live under `/TRASH/T0000000` and similar IDs, with `INFO.DAT` recording the original path and `ITEM` holding the data. Recycling uses the existing copy-then-remove transfer path: 64 KiB per file, up to 256 tree entries and eight path components. Oversized/in-use items are refused; successful earlier items in a selection can remain recycled if a later item fails. Up to 1024 record IDs are supported. Data is not journalled: interrupted/failed operations keep unfinished records for manual recovery, and the app refuses automatic restore of those records. Do not edit or recycle the `/TRASH` subtree through Files. Restore is not an overwrite operation; move/rename a conflicting original first.

On the desktop, select icons and press Delete or right-click **Recycle**. Files opens with that exact selection and asks for Y/N confirmation; nothing is recycled before Y. Cancel or close the window to leave the originals intact. Multi-selection is supported, and the shared Copy/Cut clipboard is preserved. A free application slot is required.

Permanent deletion preflights up to 32 payload entries, including the selected root, and refuses larger trees before changing data. Unfinished/corrupt recycle records remain protected. A deletion interrupted after its marker is saved cannot be restored; select it and use Delete forever again to retry. This is bounded cleanup, not guaranteed power-loss recovery.

## CI kernel smoke check

`.github/workflows/qemu-smoke.yml` builds the kernel and standard apps on Ubuntu 24.04 using `nightly-2026-10-08` with rust-src, Python 3.14.2, NASM and QEMU. It reuses `tools/smoke.py` for shell/storage basics, frame reclamation, deliberate breakpoint/panic diagnostics and Ring-3 fault/syscall checks. Guests have networking disabled and use private disposable disk fixtures. This is a smoke subset; the full release integration suite and real-hardware checks remain separate.

Compiler/tool versions, build output, the smoke transcript, and per-mode emulator debug/stderr logs are uploaded for seven days, including test failures. Startup failures retain available logs too. The new QEMU job's first GitHub execution is pending until this workflow is pushed.

`XINYI_RUST_TOOLCHAIN` selects the rustup toolchain used by nested application builds (default: `nightly`). Set it to the same toolchain as the outer Cargo command when reproducing a CI build. App build dependencies include assets and shared source files, so editing a bundled recording or shared model invalidates the app build. This pins the compiler/Python baseline; NASM/QEMU versions come from the runner OS and are recorded rather than claimed to be bit-for-bit reproducible.

### Wheel, power and message dialogs

The mouse wheel scrolls the window under the pointer without changing keyboard focus. Files, file pickers, Notepad, Terminal history, Viewer, native-size images, Applications and Recycle Bin support it; the open Apps menu scrolls by rows with the wheel or scrollbar. Page Up and Page Down move by a screen, and the arrow keys keep the selected app in view. Standard PS/2 mice still work without a wheel.

Apps now has **Shut down** and **Restart** buttons. Both show an unsaved-work confirmation; Escape cancels and Y confirms. Save your work first. File operations and pending app loading must finish before the action proceeds, and disks are synchronized before power-off or reset.

Actionable application errors, warnings and completion messages use shared, app-modal dialogs. Other windows remain usable. Enter/Space or the captured OK button acknowledges a dialog; Escape dismisses it. Long messages show Next when the client is too small. Routine progress, file positions and keyboard hints remain inline. Recycle Bin restoration/deletion and Terminal termination prompts also use centered confirmation panels.

Files also uses centered dialogs for recycling, creating files/folders, renaming and paste-as. The Recycle Bin cannot recycle itself or its contents; use its restore or permanent-delete actions instead. New information/warning/error dialogs play the matching system sound, subject to sound settings and the existing audio policy.

### Image wallpapers

Settings now has a Wallpaper panel with Choose image, Fit/Fill/Center, Apply, Save and Use colour. A sample BMP is included at `/APPS/SETTINGS/WALL.BMP`. Wallpapers use uncompressed 24/32-bit BMP files up to 768 KiB; a host converter handles PNG/JPEG inputs. See [wallpaper usage and recovery](WALLPAPER.md).
