# Xinyi 0.2.0 release preparation

The desktop release targets i686. The combined USB image offers Live desktop and Installer in both Legacy BIOS and x64 UEFI. The UEFI loader still enters the i686 desktop kernel. The separate native x64 diagnostic image is experimental and has no installer or desktop.

## Candidate checks

- Run `python tools/check_foundation.py --integration` on the candidate revision. This includes host tests, desktop and console boot, a disposable installation, Monitor, workspace switching and disk worker termination.
- Check Monitor from Apps and Ctrl+Shift+Esc. Verify window reuse, resizing, sortable columns, pause and resume, all three graphs, A: allocation and confirmation before termination.
- Run `python tools/monitor_qemu.py --disk path/to/installed.img --boot-disk --idle` on an installed BIOS image with the current app bundle. Record the ten-sample idle average separately from live usage with Monitor open.
- Build the combined USB from the same revision and app bundle. Boot both firmware modes, test both menu choices and verify that live changes disappear after reboot.
- Verify that cancelling setup preserves the target. On disposable IDE and AHCI disks, test cold boots after installation, updates and rollback with personal files intact. Check the boot medium is excluded from installation targets.
- Recheck USB storage, display modes, sound and shutdown on the Pavilion before listing hardware results for this candidate.
- Test the native preview separately with `python tools/build_x64.py` and `python tools/x64_qemu.py`. Repeat with `--memory-mib 128` and `--memory-mib 512 --high-memory`.

Build public artifacts from the same clean tagged revision and attach SHA-256
checksums. Include boot requirements, known hardware limitations, and a short
list of machines tested. Keep personal hardware reports and firmware dumps
out of the release assets.

## Stage the candidate

Use the same application package for the installed BIOS disk and combined USB. Build the ordinary kernel and run `tools/system_qemu.py --kernel KERNEL --package PACKAGE --output BIOS_IMG` first. The Live build replaces the ordinary kernel at the Cargo output path. Build that kernel with the same toolchain and `--features live`, then run `tools/build_live_usb.py --combined --kernel KERNEL --package PACKAGE --output USB_IMG`. Build the native preview separately.

After testing, run the following with Python 3.11 or newer and a new output directory.

```sh
python tools/stage_candidate.py --bios BIOS_IMG --usb USB_IMG --preview target/x64/xinyi-x64.img --output target/releases/CANDIDATE
```

The staging tool checks that the two desktop images carry identical app files, the USB contains both menu choices and the embedded UEFI volume matches the BIOS app volume. It writes only the named images and their SHA-256 manifest. Review the [0.2.0 release notes](RELEASE_NOTES_0.2.0.md) before publication.

## UEFI boot for the i686 desktop

Build the Live kernel with `cargo +nightly build --release --features live -Z build-std=core`.
Use `tools/build_live_usb.py` to prepare the 16 MiB app volume, then
`tools/build_uefi_loader.py` to embed that volume and kernel in `BOOTX64.EFI`.
The EFI loader build requires NASM and `rustup +nightly target add x86_64-unknown-uefi`.
Run `tools/build_uefi_usb.py BOOTX64.EFI IMAGE` to package the raw USB disk and
`tools/uefi_qemu.py` with x64 EDK II firmware to verify it.

This path requires Secure Boot disabled, a compatible GOP framebuffer below
4 GiB, and input supported by Xinyi's existing drivers. The loader prefers
1920x1080 and falls back through supported firmware modes. Build with
`--safe-video` for an image that requests only 800x600. The physical shell
uses GOP and the loader passes ACPI tables for power-off on compatible firmware.
Native USB keyboard and mouse support remains a separate milestone.

The Legacy BIOS installer can install to an existing FAT32 Basic Data partition
on a GPT disk with one usable EFI System Partition. Build the matching loader
with `tools/build_uefi_loader.py --installer-template` and package it with
`tools/build_installer_usb.py --efi-loader`. Setup creates `/APPS`, then publishes
`/EFI/BOOT/BOOTX64.EFI`. An existing `/APPS` or fallback boot file blocks this
path. The installer leaves partition creation and formatting to another tool.
An interrupted copy can leave files that require manual cleanup before retrying.
The **Erase for UEFI** option replaces the entire destination with a protective
MBR, primary and backup GPT tables, a 64 MiB FAT32 EFI System Partition and a
FAT32 data partition. It requires a CPU with RDRAND to create fresh GPT UUIDs.
The Legacy BIOS whole-disk install remains a separate action. The whole-disk
GPT installation and subsequent UEFI boot were also confirmed on the HP Pavilion
x360 during 0.2.0 development.

After choosing a destination, select **Legacy BIOS** for an MBR installation
with FAT16 or FAT32, or **UEFI** for GPT, FAT32 and EFI boot files. A fresh Legacy
FAT32 installation uses most of the disk. FAT16 remains available for small
drives. Matching compatible volumes can be preserved during reinstall. The combined USB can start setup in either firmware mode. Boot the installed disk in the
mode selected during setup.

A prepared GPT disk can boot Xinyi from its EFI System Partition and mount the
FAT32 data partition by UUID over AHCI. The installed loader does not embed a
Live RAM volume. QEMU tests exercise persistent writes, unchanged GPT and EFI
sectors, and refusal when two attached disks expose the same partition UUID.

The installer USB offers **Review update** for a matching installed UEFI
system. It verifies the previous loader at `/EFI/BOOT/XINYIOLD.EFI` and backs up
bundled app paths under `/SYSBAK` before replacing the loader and bundled files.
**Review rollback** restores the saved loader and backed-up apps. Personal
files, settings and app paths outside the incoming bundle are preserved. The
installer currently retains one bundled update and requires a rollback to clear
that backup before applying another. An interrupted backup before the plan is
published may require manual cleanup of `/SYSBAK`.
