"""Cold-boot a prepared GPT installation and verify persistent SATA storage."""
import argparse
from pathlib import Path
import re
import shutil
import tempfile
import time

from build_uefi_usb import build
from gpt_qemu import gpt_image
from install_qemu import fnv
from smoke import Guest, ROOT
from uefi_update_qemu import read_fat32


def change_desktop_preferences(guest, log, wait):
    pointer = [400, 300]

    def move(x, y):
        while pointer != [x, y]:
            delta = [max(-40, min(40, b-a)) for a, b in zip(pointer, (x, y))]
            guest.call("input-send-event", {"events": [
                {"type": "rel", "data": {"axis": axis, "value": value}}
                for axis, value in zip(("x", "y"), delta)
            ]})
            pointer[:] = [a+b for a, b in zip(pointer, delta)]
            time.sleep(.045)

    def button(down):
        guest.call("input-send-event", {"events": [
            {"type": "btn", "data": {"button": "left", "down": down}}
        ]})
        time.sleep(.12)

    def click(x, y):
        move(x, y)
        button(True)
        button(False)

    wait("Display: active 1920x1080, scale 100%")
    click(62, 66)
    wait("path=/APPS/FILES/FILES.BIN")
    wait("Multiwindow: open pid=1")
    guest.key("alt-f4")
    wait("Taskbar: pids=0,0,0,0")

    guest.key("meta_l")
    guest.type("settings")
    move(38, 660)  # The first match in Apps after the Super-key search.
    button(True)
    move(480, 65)
    button(False)
    wait("Desktop: shortcut saved /DESKTOP/SETTINGS.LNK")
    click(480, 65)
    wait("client=640x416")
    match = re.search(r"Multiwindow: open pid=(\d+) .*client=640x416 pos=(\d+),(\d+)", log.read_text())
    assert match, log.read_text()
    pid, x, y = map(int, match.groups())
    for _ in range(4):  # 1920x1080 -> 800x600 -> 1024x768 -> 1280x720 -> 1280x1024.
        click(x + 8 + 540, y + 34 + 259)
    click(x + 8 + 540, y + 34 + 298)  # 125%.
    click(x + 8 + 540, y + 34 + 337)
    wait("Display saved. Reboot for the UEFI output mode")
    guest.dismiss_dialogs(pid, wait=True)
    guest.key("alt-f4")
    wait("Multiwindow: close request pid=" + str(pid))


def save_usb_reports(guest, log, wait):
    match = re.search(r"Multiwindow: open pid=(\d+) .*client=600x400 pos=(\d+),(\d+)", log.read_text())
    assert match, log.read_text()
    pid, x, y = map(int, match.groups())
    pos = [400, 300]  # Xinyi's initial desktop pointer position.
    dest = [x + 8 + 330, y + 34 + 18]
    while pos != dest:
        delta = [max(-40, min(40, b-a)) for a, b in zip(pos, dest)]
        guest.call("input-send-event", {"events": [
            {"type": "rel", "data": {"axis": axis, "value": value}}
            for axis, value in zip(("x", "y"), delta)
        ]})
        pos = [a+b for a, b in zip(pos, delta)]
        time.sleep(.04)

    for filename in ("HARDWARE.TXT", "HARDWR01.TXT"):
        for down in (True, False):
            guest.call("input-send-event", {"events": [
                {"type": "btn", "data": {"button": "left", "down": down}}
            ]})
            time.sleep(.10)
        wait(f"Saved /{filename} on the mounted drive.")
        guest.dismiss_dialogs(pid, wait=True)
        if filename == "HARDWARE.TXT":
            guest.call("device_add", {"driver": "usb-storage", "bus": "xhci.0", "drive": "usbdrive"})
            time.sleep(.4)


def save_wallpaper(guest, log, wait):
    guest.key("ctrl-esc")
    guest.type("settings\n")
    wait("client=640x416")
    match = re.search(r"Multiwindow: open pid=(\d+) .*client=640x416 pos=(\d+),(\d+)", log.read_text())
    assert match, log.read_text()
    pid, x, y = map(int, match.groups())
    pointer = [400, 300]

    def click(client_x, client_y):
        target = [x + 8 + client_x, y + 34 + client_y]
        while pointer != target:
            delta = [max(-40, min(40, b-a)) for a, b in zip(pointer, target)]
            guest.call("input-send-event", {"events": [
                {"type": "rel", "data": {"axis": axis, "value": value}}
                for axis, value in zip(("x", "y"), delta)
            ]})
            pointer[:] = [a+b for a, b in zip(pointer, delta)]
            time.sleep(.035)
        for down in (True, False):
            guest.call("input-send-event", {"events": [
                {"type": "btn", "data": {"button": "left", "down": down}}
            ]})
            time.sleep(.12)

    time.sleep(.3)
    click(556, 86)
    guest.key("ret")  # Choose the bundled BMP from Settings' default path.
    click(64, 356)
    wait("Wallpaper: applied mode=0 path=/APPS/SETTINGS/WALL.BMP saved=false reused=false")
    guest.dismiss_dialogs(pid, wait=True)
    click(176, 356)
    wait("Wallpaper: applied mode=0 path=/APPS/SETTINGS/WALL.BMP saved=true reused=true")
    guest.dismiss_dialogs(pid, wait=True)
    guest.key("alt-f4")
    wait(f"Scheduler: exit pid={pid}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for argument in ("loader", "apps-disk", "qemu", "firmware", "vars"):
        parser.add_argument("--" + argument, type=Path, required=True)
    parser.add_argument("--usb-report", action="store_true")
    parser.add_argument("--desktop-preferences", action="store_true")
    parser.add_argument("--wallpaper", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(dir=ROOT / "target") as tmp:
        work = Path(tmp)
        image = work / "system.img"
        before = gpt_image(image, args.apps_disk, esp=build(args.loader.read_bytes()))
        usb_disk = work / "usb.img"
        usb_before = b"Xinyi USB report test".ljust(1024 * 1024, b"\x00")
        if args.usb_report:
            usb_disk.write_bytes(usb_before)
        for phase in ("write", "read", "duplicate"):
            variables = work / "vars.fd"
            shutil.copyfile(args.vars, variables)
            devices = ["-machine", "q35", "-drive",
                       f"if=pflash,format=raw,readonly=on,file={args.firmware.as_posix()}",
                       "-drive", f"if=pflash,format=raw,file={variables.as_posix()}"]
            if args.usb_report and phase == "write":
                devices += ["-device", "pcie-pci-bridge,id=usbbridge",
                            "-device", "nec-usb-xhci,id=xhci,bus=usbbridge",
                            "-drive", f"if=none,id=usbdrive,format=raw,file={usb_disk.as_posix()}"]
            if phase == "duplicate":
                clone = work / "clone.img"
                shutil.copyfile(image, clone)
                duplicate_before = image.read_bytes()
                devices += ["-drive", f"if=ide,index=1,format=raw,file={clone.as_posix()}"]
            guest = Guest(str(args.qemu), None, work, disk=image, extra_args=devices,
                          memory_mib=256, boot_message=None)
            try:
                log = work / "debug.log"
                def wait(needle):
                    deadline = time.monotonic() + 35
                    while needle not in log.read_text(errors="replace"):
                        assert time.monotonic() < deadline, log.read_text(errors="replace")[-2000:]
                        time.sleep(.12)
                wait("Desktop scheduler: ready")
                if phase == "duplicate":
                    wait("UEFI system volume unavailable: invalid FAT chain or inconsistent metadata")
                    assert "UEFI: persistent FAT32 system volume ready" not in log.read_text()
                    assert image.read_bytes() == duplicate_before == clone.read_bytes()
                    continue
                wait("UEFI: persistent FAT32 system volume ready")
                if args.wallpaper:
                    wait("Display: active 1920x1080, scale 100%")
                    if phase == "write":
                        save_wallpaper(guest, log, wait)
                    else:
                        from PIL import Image
                        with Image.open(ROOT / "assets/images/sample.bmp") as bmp:
                            sample = bmp.convert("RGB").getpixel((bmp.width//2, bmp.height//2))
                        path = work / "wallpaper.png"
                        guest.call("screendump", {"filename": str(path), "format": "png"})
                        with Image.open(path) as desktop:
                            assert desktop.convert("RGB").getpixel((960, 512)) == sample
                if args.desktop_preferences:
                    if phase == "write":
                        change_desktop_preferences(guest, log, wait)
                    else:
                        wait("Display: active 1280x1024, scale 125%")
                        assert "desktop in" not in log.read_text(), "Expected native GOP mode, not a centered desktop"
                guest.key("ctrl-esc")
                guest.type("hardware\n")
                wait("client=600x400")
                if args.usb_report and phase == "write":
                    save_usb_reports(guest, log, wait)
                guest.key("ctrl-alt-k")
                time.sleep(.25)
                guest.key("esc")
                if args.desktop_preferences and phase == "write":
                    # The first Escape clears the selected shortcut on the desktop.
                    time.sleep(.15)
                    if "Boot: console ready" not in log.read_text():
                        guest.key("esc")
                wait("Boot: console ready")
                if phase == "write":
                    guest.type("touch /docs/persist.txt\n")
                    guest.type("write /docs/persist.txt permanent\n")
                guest.type("cat /docs/persist.txt\n")
                # The physical shell has no VGA memory on UEFI. Use the power
                # path to flush, and independently inspect bytes after exit.
                guest.type("shutdown\n")
                wait("Power: disks synchronized")
                assert guest.process.wait(timeout=15) == 0
            finally:
                guest.close()
            data = image.read_bytes()
            assert data != before
            prefix = 65536 * 512
            assert data[:prefix] == before[:prefix], "GPT metadata or EFI partition changed"
            assert data[-64*512:] == before[-64*512:], "Backup GPT changed"
            assert b"PERSIST TXT" in data[prefix:] and b"permanent" in data[prefix:]
            if phase == "write":
                installed = data
                if args.wallpaper:
                    assert read_fat32(data, 65536, "WALL.CFG") == b"XINYI-WALL 1\n0\n/APPS/SETTINGS/WALL.BMP\n"
                    print("PASS wallpaper preview and cached save at 1920x1080 on UEFI FAT32")
                if args.desktop_preferences:
                    assert read_fat32(data, 65536, "DISPLAY.CFG") == b"XDP2\x00\x05\x00\x04\x7d"
                    assert read_fat32(data, 65536, "DESKTOP/SETTINGS.LNK") == b"XSL1SETTINGS"
                if args.usb_report:
                    empty = read_fat32(data, 65536, "HARDWARE.TXT")
                    connected = read_fat32(data, 65536, "HARDWR01.TXT")
                    for expected in (b"USB diagnostic (xHCI)", b"0/0/0/0", b"Before handoff PORTSC", b"After settling PORTSC", b"USB probe complete."):
                        assert expected in empty, empty
                    expected = f"USB storage: 2048 sectors, LBA 0 read checksum {fnv(usb_before[:512]):08x}"
                    assert expected.encode() in connected, connected
                    assert usb_disk.read_bytes() == usb_before
                    print("PASS Hardware USB diagnostic exports empty and attached results to persistent files")
            else:
                assert data == installed, "Read-only reboot unexpectedly changed disk bytes"
    print("PASS UEFI SATA boot, persistent FAT32 writes, unchanged GPT/ESP and duplicate UUID refusal")


if __name__ == "__main__":
    main()
