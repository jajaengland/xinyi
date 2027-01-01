# Xinyi 0.2.0

January 1, 2027

Xinyi is an experimental, vibe-coded hobby OS. Try it in a virtual machine first. The desktop and applications run on i686, including when booted through x64 UEFI.

## Choose an image

| File | Size | Use |
| --- | ---: | --- |
| `xinyi-0.2.0-usb.img` | 47 MiB | Live desktop and graphical installer for Legacy BIOS or x64 UEFI |
| `xinyi-0.2.0-bios.img` | 16 MiB | Installed desktop on a writable BIOS virtual disk |
| `xinyi-0.2.0-x64-preview.img` | 32 MiB | Experimental native x64 UEFI diagnostic console only |

Check the download against `SHA256SUMS.txt`. To try the installed desktop with 128 MiB of RAM and discard changes on exit, run

```sh
qemu-system-i386 -m 128M -drive file=xinyi-0.2.0-bios.img,format=raw,if=ide -snapshot -nic none
```

For a USB, write the combined image in raw/DD mode. **Writing the image overwrites the USB. Whole-disk installation erases the selected destination.** Back up important files first. Choose **Live desktop** for a temporary RAM session. Live changes disappear at reboot. For UEFI, disable Secure Boot and use a machine with compatible GOP graphics and supported keyboard and pointer input.

## Highlights

- One startup menu for Live and Installer. Choose BIOS or UEFI installation, with FAT32 support and maintenance options on compatible UEFI installations.
- Drive letters in Files with the system volume at A:, plus read-only access to supported secondary partitions and USB storage.
- A redesigned desktop with workspaces, left-side window controls, app shortcuts and display settings.
- Monitor opens with **Ctrl+Shift+Esc**. Inspect CPU, RAM and disk activity over the last minute, sort processes or check the idle desktop reading.
- Terminal clipboard support, improved shell tools and a separate native x64 console preview.

## Limits and testing

- App access varies by manifest. Only run applications you trust. Native USB keyboard and mouse support is incomplete. Audio, display modes and power-off depend on hardware.
- UEFI maintenance keeps one rollback generation. Keep an independent backup. The rollback test used an earlier development installer. It does not establish an upgrade path from every older release.
- Tested in QEMU with SeaBIOS and EDK II, IDE and AHCI disks, and emulated USB storage. Tests covered live reset, installation, cold boot, application fault recovery and rollback after an interrupted update. The x64 preview booted at 128, 256 and 512 MiB, including memory mapped above 4 GiB.
- Physical testing was limited. The checks above used virtual hardware. Please report the machine model, boot mode and steps to reproduce any issues.
