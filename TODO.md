# Roadmap

## Architecture roadmap

Maintain i686 and x86-64 as long-term targets in this repository. Keep shipping features and fixes for the 32-bit desktop as the 64-bit kernel gains desktop support. Share portable code and keep separate boot images. Keep networking deferred.

For shared changes, run both boot checks after building each target. Use `python tools/desktop_boot_qemu.py` for i686 and `python tools/x64_qemu.py` for x86-64. Test features on both builds as they become available.

- [x] Share UEFI graphics setup and build an independent x64 diagnostic disk.
- [x] Verify native long-mode entry after ExitBootServices, a private stack, memory reporting and interactive framebuffer console under QEMU.
- [x] Install x64 boot frame allocation, kernel page tables, GDT, IDT, basic exception handlers and a PIT timer. Verify a page table root above 4 GiB.
- [x] Enable IRQ1 on x64, share the i686 keyboard decoder and verify console editing and command recall in QEMU.
- [x] Recycle physical frames, back a 1 MiB kernel heap, enforce page permissions and verify emergency stack switching with a guard-page fault.
- [x] Add cooperative kernel tasks with guarded stacks. Verify context switching, timed sleep, yielding, slot reuse and cleanup.
- [x] Add timer preemption with protected stack switches and heap operations. Verify two CPU-bound tasks make progress alongside console input and release their memory.
- [ ] Add user address spaces and system calls. Port shared desktop services and native ELF64 applications.
- [ ] Widen storage addressing and prototype XinyiFS on disposable images, retaining FAT interoperability.
- [ ] Expand shell pipelines and application portability.

## Desktop and storage milestones

1. **Storage you can rely on.** Make USB drives appear reliably in Files when plugged in. Add safe eject, support for multiple devices, and consistent progress and cancellation for large copies. Keep new removable-volume support read-only until disconnect and recovery tests pass. Verify on the Pavilion and in QEMU.
2. **Recoverable installs and updates.** Grow FAT32 support for everyday folder and file operations on BIOS and UEFI. Make the installer recognise existing Xinyi installations and preserve user files during upgrades. Add a recovery workflow and test interrupted updates on disposable disks.
3. **A faster desktop on real hardware.** Measure window dragging, repainting, and display latency at 1080p on the Pavilion. Use those measurements to prioritise frame pacing, redraw fixes, and better scaling. Verify that saved display settings recover cleanly from an unsupported mode.
4. **A stronger application platform.** Review process isolation and filesystem permissions. Add per-file access grants and resource limits, and define a versioned SDK ABI once compatibility tests are in place. Keep offline packages as the way to install third-party apps while this work is underway.
5. **Networking and an app repository (late milestone).** Finish the storage, recovery, desktop, and application-platform milestones before expanding networking. The existing experimental network stack stays off by default, with a developer-only shell opt-in for the current boot. Test recovery and app isolation and add signed offline packages before considering a repository with signed metadata and verified downloads.

Start with USB detection, mounting, and removal as one end-to-end hardware milestone. Keep shell scripting, pipes, and redirection as separate backlog work.

- [x] Wait for a stable USB link before automatically probing it, add Apps-menu eject for the mounted drive, and batch reads from removable storage.
- [x] Show multiple supported partitions from one USB disk as separate drive letters and eject them together.
- [x] Accept drive-letter paths in the shell and list the same drive letters as Files with `volumes`.
- [x] Enumerate multiple read-only partitions on additional internal disks.
- [x] Expose supported read-only data partitions on the active system disk while keeping the active system partition at A:.
- [x] Add drive selection to shared Open and Save dialogs.
- [x] In QEMU, unplug a USB drive during a Files copy and verify the disconnect dialog, no partial destination, and successful remount.
- [x] Give each xHCI slot separate device context and transfer rings. Verify a disk stays readable after another disk is probed on the same controller.
- [x] Automatically mount two USB disks on one xHCI controller. In QEMU, unplug one during a copy and verify the other remains readable.
- [x] Keep attached volumes at their assigned drive letters across USB hotplug and support physical-shell eject by drive letter.
- [ ] Verify detection, copying, eject, and reinsertion on the Pavilion. Add per-drive eject to Files.

- [x] Find installed UEFI systems by their loader's partition ID and open the maintenance page automatically.
- [x] On disposable QEMU disks, interrupt UEFI updates during backup staging and after the first app change. Verify rollback, a cold boot, and a successful retry that preserves user files.
- [ ] Test interruption during EFI loader replacement and validate update recovery on real hardware.

## Everyday desktop shortcuts and features

Existing controls include Super and Ctrl+Esc for Apps, Alt+Tab and
Shift+Alt+Tab for switching windows, and Alt+F4 for closing. Files has F2
rename, F5 refresh, Alt+Left/Right history, Alt+Enter properties and
Ctrl+C/X/V. Notepad already has Ctrl+N/O/S, Ctrl+Shift+S and Ctrl+Z/Y.
Terminal reserves Ctrl+C for interrupt and uses Ctrl+Shift+C to copy.

### First pass

- [x] Scroll the Start menu app list by rows with the wheel or a draggable scrollbar. Keep search and power controls fixed and scroll the keyboard selection into view.

- [x] Give Files an editable address bar with Ctrl+L, Alt+Up for the parent folder, and Ctrl+Shift+N for New Folder.
- [x] Add Notepad Find with Ctrl+F and next/previous match shortcuts.
- [x] Add Notepad Replace and Replace All with one-step undo.
- [ ] Make Tab and Shift+Tab, Enter, Escape, and visible keyboard focus consistent across apps, menus, and dialogs. Return focus to the invoking control on close.
- [x] Add a searchable desktop shortcut reference.
- [ ] Show the relevant shortcut beside more menu actions.

### Follow-up

- [x] Open Files with Super+E and distinguish it from a Super tap to open Apps.
- [x] Use Super+D to show the desktop or restore the windows it hid.
- [x] Add Super+Arrow for window snapping and maximise/restore.
- [x] Ship Monitor as a resizable application with 60-second graphs, sortable process details and an idle desktop baseline.
- [x] Add Print Screen capture to a file and Monitor through Apps and Ctrl+Shift+Esc. Show CPU, RAM, drive allocation, process I/O and confirmed termination.
- [ ] Add folder search in Files, Empty Recycle Bin with confirmation, and safe eject for supported removable drives.
- [ ] Review clipboard size and Unicode support. Keep text and file clipboard behaviour predictable across apps.

Check keyboard-only workflows and conflicts with VM host shortcuts before
settling the bindings. Test the same workflows on the Pavilion.

## Selected major milestones (in order)

1. [x] Initial audio system: AC97 PCM output, media permissions and WAV Player with bundled dndt recording.
   - [x] Voice system sounds, shared info/notification clip, volume/mute/preview, saved settings and playback debounce.
2. [x] Graphics and fonts foundation: shared pixel metrics, proportional UI text, wrapping/clipping, faster glyph drawing and Fonts demo.
3. [x] Desktop shell redesign: bottom taskbar, searchable launcher, desktop shortcuts, clock, sound popup and new window chrome.
4. [ ] Application system (installation, metadata, associations and permissions UX).
   - [x] Filesystem manifests, metadata-driven launcher, restrictive loader profiles, TXT/WAV/data associations and bundle-preserving OS installation.
   - [x] Per-app folders and confirmed Files installation/removal, staged publication, asset copying and running-app refusal.
   - [x] Versioned staged updates, explicit rollback/finalize, and a 64-app paged/searchable launcher.
   - [x] Files install/update/removal review: identity, version, target, access explanation, captured confirm/cancel and metadata-change refusal.
   - [x] Initial offline .XAP package builder and manager install/update review, bounded corruption/path checks and temporary extraction cleanup.
   - [ ] Further app isolation review and publisher authentication before downloadable apps.
   - [x] Initial Applications manager: installed-bundle list, versions/access details, paging, launch, folder inspection and confirmed removal.
   - [x] Manager install/update review and retained-backup restore/discard controls.
   - [x] Per-drive default-app selection, reset, declared-type validation and stale-preference errors.
   - [x] Initial saved per-bundle restrictions, kernel loader enforcement, next-launch permission controls and reset.
   - [ ] Further isolation review, including trusted-code policy tampering and executable copies outside bundles.

## Foundation phase before broader feature work

External review reinforces the need to consolidate the existing OS before expanding it further. Treat claims against the checked-out source: README, architecture/SDK documentation and substantial host/QEMU tests already exist; adding duplicate documentation or another independent emulator harness is not the priority. Existing tests are useful evidence, not a security audit or proof of correctness.

1. [x] Make the existing build/test pipeline reproducible: document/pin the supported toolchain and dependencies, add one discoverable host-test entry point, and separate quick checks from full disposable-image release checks.
   - [x] One native host-test entry point (`tools/test_host.py`), suite selection, timeouts, failure exit codes and per-run logs/JSON results.
2. [x] Add GitHub Actions for host tests and a practical headless QEMU smoke subset, retaining failure logs and captures. Full release/hardware coverage remains separate; do not imply all tests run in CI.
   - [x] Host-only Windows/Ubuntu workflow with pinned compiler/Python, commit-pinned actions, read-only permissions and failure artifacts. Windows and Ubuntu host jobs passed on commit 6015e6a.
   - [x] Headless kernel/QEMU smoke workflow with pinned nightly/Python, matching nested app toolchain and failure/startup evidence.
   - [x] Verified [successful QEMU CI on 63919f5](https://github.com/jajaengland/xinyi/actions/runs/47433797607). Local changes require another run after push.
3. [x] Review syscall/user-memory boundaries systematically: overflow and range checks, readable/writable mappings, ownership, capability checks, deferred-request lifetimes, IRQ/preemption assumptions and process cleanup. Record verified findings and add targeted regression tests for fixes.
   - [x] First bounded source review and adversarial console/clipboard/heap tests in foreground and scheduled processes; scope, evidence and remaining work recorded in `SECURITY_REVIEW.md`. No new defect confirmed in this pass.
   - [x] Focused queued-owner cancellation and active-owner deferred-termination checks, with exact data, live Counter, slot reuse, stale-volume rejection and frame balance; native IDE and BIOS IDE passed locally. Broader coverage remains outstanding.
   - [x] Recorded the service-family review, ownership and scheduling assumptions in SECURITY_REVIEW.md. Tested shared deferred routing, capability gates and epoch checks. Broader runtime and hardware coverage remains open.
4. [x] Inventory the existing syscall numbers, argument layouts, errors and capability rules in the SDK documentation; add ABI/layout and compatibility checks before promising a stable ABI.
5. [x] Extract shell dispatch/diagnostics from main.rs in small behaviour-preserving steps after a reliable test baseline. Avoid a broad kernel rewrite alongside security fixes.

Use `python tools/check_foundation.py --integration` for the local baseline. See `sdk/SYSCALLS.md`, `tools/abi_tests.rs` and `SECURITY_REVIEW.md` for coverage. A passing baseline does not constitute a security audit. Networking remains deferred and disabled by default. Broader desktop/application features below follow this consolidation phase unless explicitly reprioritized.

## Desktop and application backlog

Networking development is deferred; it remains off by default behind the developer command. Native USB input and broader laptop audio support are also deferred.

- [x] Desktop icon rearrangement with grid snapping and saved positions.
- [x] Desktop context menus for opening items/the folder and resetting saved positions.
- [x] Desktop Ctrl/Shift multiple selection, batch drag transfers and group rearrangement.
- [x] Desktop arrow/Home/End navigation, Shift ranges, Ctrl+A, Space toggle and Enter opening.
- [x] Shared desktop/Files Copy, Cut and Paste with collision prompts.
- [x] Files Recycle action, Recycle Bin app and desktop shortcut.
- [x] Desktop Delete/right-click Recycle with confirmed captured multi-selection.
- [ ] Richer desktop batch actions.
- [x] Initial Recycle Bin and confirmed restore with collision refusal.
- [x] Confirmed permanent deletion of selected Recycle Bin records, bounded preflight and marked deletion retry.
- [ ] Empty Bin and unfinished/corrupt recycle-record recovery UX.
- [x] Files whole-folder Name/Type/Bytes sorting, reversible headings, draggable columns, Back/Forward history and file properties.
- [x] Files icon/compact views with shared selection/drop geometry, persistent favourite folders and per-item copy/move progress.
- [x] Read-only BMP Image viewer, bounded RGB pixel tiles, fit/native panning, associations and file drops.
- [x] BMP wallpaper selection, cached Fit/Fill/Center rendering, saved preferences and host PNG/JPEG conversion.
- [ ] Native PNG/JPEG decoding and image thumbnails.
- [x] Versioned app updates with an app-bound retained backup, rollback/finalize, and launcher pagination beyond 16 apps.
- [ ] Further app isolation and kernel hardening before downloadable apps.

- [x] Alt+Tab / Shift+Alt+Tab window switching, Alt+F4 close requests and Ctrl+Esc Apps keyboard navigation.
- [x] Queued desktop application file operations with a block-bounded worker and visible I/O activity.
- [x] Yielding desktop executable reads, cancellation, progress and guarded launch publication.
- [ ] Extend queued I/O to kernel shell filesystem commands and catalog refreshes.
- [x] PS/2 wheel negotiation, pointer-targeted scrolling, shared app-modal error/warning/info dialogs, and confirmed Apps shutdown/restart.
- [ ] Smaller application layouts and richer shared focus/accessibility conventions.
- [x] Process listing/control for real desktop jobs through Terminal `ps` / `kill PID`.

## Available now

- BIOS boot, IDE/BIOS boot-drive storage and bootable installation.
- FAT16 folders, file deletion/rename and bounded recursive copy/move.
- Protected flat/ELF32 programs, writable ELF data/BSS, private heaps, stack guards and timer preemption.
- Desktop with a bottom taskbar, off-screen clipping, minimize/restore and opt-in resize/maximize.
- Files with shared selections, context menus and conflict handling.
- Notepad with 64 KiB documents, scrolling, selection, four undo steps and Open/Save dialogs.
- Terminal using the shared shell, text-app handoff, scrollback and clipboard.
- Settings for persistent desktop/title colours; ACPI shutdown with a halted fallback.
- Disposable QEMU checks for persistence, isolation, UI behaviour and memory cleanup.

## Later work

- [x] Larger static ELF executable files (1 MiB), packaging/installation and isolated BigDemo.
- [ ] Growable stacks and stronger execute permissions.
- [x] Initial positional file APIs: 1 MiB files, 16 KiB chunks, copy-on-write edits and read-only Viewer.
- [ ] Efficient staged streaming writers.
- [x] Initial immutable read-only/isolated launch profiles, legacy/new syscall enforcement, PTY bypass prevention and Viewer defaults.
- [ ] Per-file grants, untrusted-by-default launch UX, executable authenticity and resource quotas before exposing networking to untrusted apps.
- [ ] Pipes and shell scripting.
  - [x] Saved inspection scripts with line-numbered validation in the console and desktop Terminal.
  - [ ] Command status, redirection, and process I/O for general-purpose scripts.
- [x] Native proportional UI fonts and shared pixel layout.
- [ ] Unicode and loadable/scalable fonts.
- [ ] Shared driver interfaces; native AHCI/SATA, USB and audio backends.
  - Broader audio support deferred by request; real-hardware report: HP Pavilion x360 laptop, built-in speakers. Identify controller/codec before choosing HDA/DSP work.
- [ ] Graphics acceleration and broader hardware compatibility.
- [ ] FAT32/larger volumes when needed, while retaining FAT16 support.
- [ ] UEFI boot.
- [x] Initial RTL8139 Ethernet, bounded ARP/IPv4/UDP/DHCP/ICMP, lease renewal, status and background ping.
- [ ] DNS lookup, TCP and downloads; explicit socket permissions/quotas before application networking.
- [ ] Additional wired controllers and Wi-Fi.

## Reliability

- [ ] Reduce mutable-static references and remaining compiler warnings.
- [ ] Extend malformed-input testing and harden executable/user-memory permissions.
- [x] Read-only FAT16 audit, confirmed orphan cleanup and interrupted-write/cleanup tests.
- [ ] Journal or broader metadata recovery and interrupted installation handling.
- [ ] Widen block/partition geometry beyond u32 sector counts.

Keep generated artifacts out of Git. Update the relevant docs and run checks appropriate to each change before marking it complete.

- [x] Desktop Files drag/drop: multi-selection, folder targets, Copy/Shift-move, feedback, cancellation and clipboard independence.
- [x] Persistent wallpaper file/folder icons, Files/wallpaper transfers, and drops into Notepad/Player.

- [x] Selectable desktop resolutions, persisted preference, VBE fallback and dynamic desktop/window geometry; Files and Image use the larger work area.
- [x] Desktop font/UI scaling at 100%, 125% and 150%, shared logical input/rendering, saved preference and safe fallback.
- [ ] Graphics/display follow-up: graphical mode/scale selection, vector/anti-aliased fonts and broader hardware validation.


## Current visual upgrade sequence

1. [x] Higher-resolution desktop and font/UI scaling foundation.
2. [ ] Refresh the desktop design and apply consistent controls, spacing and menus across the standard apps.
   - [x] First shell styling pass: adaptive wallpaper, launcher cards, task icons/active indicators and coordinated panel/window colours.
   - [x] Files: simplified primary toolbar, navigation/address row, More menu, matching selection/popup colours and separate page controls.
   - [x] Settings: grouped appearance/sound panels, reusable flat buttons, highlighted Save, volume meter and hover feedback.
   - [x] Notepad toolbar/confirmations and shared Open/Save dialogs use flat controls, focused-button outlines and coordinated panels.
   - [x] Player and Image Viewer: shared flat controls, coordinated media panels and active Fit/1:1 mode; Image buttons use captured release/cancel behaviour.
   - [x] Terminal flat scrollbar, Hex Viewer header/status panels and distinct Recycle Bin action buttons.
   - [x] Core app consistency pass: flat editor/dialog scrollbars, Fonts controls and immediate toolbar/dialog hover repaint.
   - [ ] Remaining legacy/demo controls and future keyboard-navigation polish.
3. [ ] Extend the application system with richer bundles and shared app UI components.

- [x] Initial storage performance pass: larger verified BIOS read cache, cheaper bounded cached-read checkpoints and byte-verified desktop benchmark.
- [ ] Storage follow-up: multi-sector transfers and measured allocation/metadata optimisations while preserving recovery guarantees.
