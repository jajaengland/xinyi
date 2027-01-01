"""Verify that an x64 UEFI Live USB reaches the desktop and starts an app."""
import argparse
from pathlib import Path
import re
import shutil
import tempfile
import time

from smoke import Guest, ROOT
from install_qemu import fnv
from fat32_qemu import fixture


def check_drag(guest, work, log, resolution):
    match = re.search(r"client=600x400 pos=(\d+),(\d+)", log.read_text())
    x, y = map(int, match.groups())
    pointer = [400, 300]

    def move(x, y):
        while pointer != [x, y]:
            dx = max(-40, min(40, x - pointer[0]))
            dy = max(-40, min(40, y - pointer[1]))
            guest.call("input-send-event", {"events": [
                {"type": "rel", "data": {"axis": axis, "value": value}}
                for axis, value in [("x", dx), ("y", dy)]
            ]})
            pointer[0] += dx
            pointer[1] += dy
            time.sleep(.04)

    def drag(x, y, dx, dy):
        move(x, y)
        for down in (True, False):
            guest.call("input-send-event", {"events": [
                {"type": "btn", "data": {"button": "left", "down": down}}
            ]})
            time.sleep(.12)
            if down:
                move(x + dx, y + dy)

    def scene():
        move(10, 50)
        time.sleep(.3)
        path = work / "drag.ppm"
        guest.call("screendump", {"filename": str(path)})
        magic, dimensions, maximum, pixels = path.read_bytes().split(b"\n", 3)
        width, height = map(int, resolution.split("x"))
        assert (magic, dimensions, maximum) == (b"P6", f"{width} {height}".encode(), b"255")
        # Exclude the taskbar clock. These rows cover both window positions.
        return pixels[:width * (height - 64) * 3]

    before = scene()
    drag(x + 32, y + 13, 60, 35)
    assert scene() != before, "Window did not move"
    drag(x + 92, y + 48, -60, -35)
    assert scene() == before, "Dragging back left changed pixels or cursor trails"
    print("PASS GOP window drag and cursor restoration")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("--qemu", type=Path, required=True)
    parser.add_argument("--firmware", type=Path, required=True)
    parser.add_argument("--vars", type=Path, required=True)
    parser.add_argument("--screenshot", type=Path)
    parser.add_argument("--shell-screenshot", type=Path)
    parser.add_argument("--check-drag", action="store_true")
    parser.add_argument("--usb-probe", action="store_true")
    parser.add_argument("--mount-boot-usb", action="store_true")
    parser.add_argument("--automatic-usb", action="store_true")
    parser.add_argument("--configure-live-display", action="store_true")
    parser.add_argument("--combined", action="store_true", help="Verify the startup menu and both destinations")
    parser.add_argument("--menu-screenshot", type=Path)
    parser.add_argument("--resolution", help="Expected GOP mode (combined 1920x1080, standalone 800x600)")
    parser.add_argument("--memory-mib", type=int, default=256, help="Guest RAM in MiB")
    args = parser.parse_args()
    if args.resolution is None:
        args.resolution = "1920x1080" if args.combined else "800x600"
    before = args.image.read_bytes()
    with tempfile.TemporaryDirectory(dir=ROOT / "target") as tmp:
        work = Path(tmp)
        vars_file = work / "vars.fd"
        shutil.copyfile(args.vars, vars_file)
        image = work / "live.img"
        image.write_bytes(before)
        usb_data = work / "probe.img"
        if args.automatic_usb:
            fixture(usb_data, None, apps=False)
        else:
            usb_data.write_bytes(b"UEFI USB probe".ljust(1024*1024, b"\x00"))
        usb_before = usb_data.read_bytes()
        guest = Guest(str(args.qemu), None, work, attach_disk=False, boot_message=None,
                      memory_mib=args.memory_mib, extra_args=[
            "-machine", "q35",
            "-drive", f"if=pflash,format=raw,readonly=on,file={args.firmware.as_posix()}",
            "-drive", f"if=pflash,format=raw,file={vars_file.as_posix()}",
            # A conventional PCI bridge keeps the non-prefetchable xHCI BAR
            # below 4 GiB, as required by Xinyi's 32-bit kernel.
            *(["-device", "pcie-pci-bridge,id=usbbridge", "-device", "nec-usb-xhci,id=xhci,bus=usbbridge"]
              if args.usb_probe or args.mount_boot_usb or args.automatic_usb else ["-device", "qemu-xhci,id=xhci"]),
            "-drive", f"if=none,format=raw,id=stick,file={image.as_posix()}",
            "-device", "usb-storage,bus=xhci.0,drive=stick,bootindex=1",
            "-blockdev", f"driver=file,node-name=probefile,filename={usb_data.as_posix()}",
            "-blockdev", "driver=raw,file=probefile,node-name=probedisk",
        ])
        try:
            log = work / "debug.log"
            def wait(message):
                deadline = time.monotonic() + 60
                while message not in log.read_text(errors="replace"):
                    if time.monotonic() >= deadline:
                        raise AssertionError(log.read_text(errors="replace")[-2500:])
                    time.sleep(.1)
            if args.combined:
                wait("Boot media: startup menu ready")
                assert "Desktop scheduler: ready" not in log.read_text()
                if args.menu_screenshot:
                    guest.call("screendump", {"filename": str(args.menu_screenshot.resolve()), "format": "png"})
                guest.key("down")
                guest.key("ret")
                wait("Setup: drive selection ready")
                guest.key("esc")
                deadline = time.monotonic() + 20
                while log.read_text().count("Boot media: startup menu ready") < 2:
                    assert time.monotonic() < deadline, log.read_text()[-2500:]
                    time.sleep(.1)
                # The pointer starts centered, between the two menu options.
                guest.call("input-send-event", {"events": [
                    {"type": "rel", "data": {"axis": "y", "value": -30}}
                ]})
                time.sleep(.1)
                for down in (True, False):
                    guest.call("input-send-event", {"events": [
                        {"type": "btn", "data": {"button": "left", "down": down}}
                    ]})
                    time.sleep(.1)
            wait("Desktop scheduler: ready")
            wait("Live: UEFI RAM volume ready")
            wait("Graphics: UEFI GOP framebuffer")
            wait(f"Display: active {args.resolution}, scale 100%")
            if args.screenshot:
                time.sleep(.3)
                guest.call("screendump", {"filename": str(args.screenshot.resolve()), "format": "png"})
            guest.key("ctrl-esc")
            guest.type("hardware\n")
            wait("client=600x400")
            if args.automatic_usb:
                guest.call("device_add", {"driver": "usb-storage", "bus": "xhci.0",
                                          "port": "2", "drive": "probedisk", "id": "hotplug"})
                wait("USB storage: automatically mounted")
                # The first published mount must be the added flash drive, not the Live medium.
                history = log.read_text()
                assert f"USB storage: {len(usb_before)//512} sectors, LBA 0 read checksum {fnv(usb_before[:512]):08x}" in history
                guest.call("device_del", {"id": "hotplug"})
                wait("USB storage: automatically detached")
                print("PASS UEFI Live automatic mounting and removal of a second USB drive")
            if args.check_drag:
                check_drag(guest, work, log, args.resolution)
            if args.shell_screenshot or args.usb_probe or args.configure_live_display or args.mount_boot_usb:
                guest.key("ctrl-alt-k")
                time.sleep(.3)
                guest.key("esc")
                wait("Boot: console ready")
                guest.type("echo uefi shell works\n")
                time.sleep(.4)
                if args.shell_screenshot:
                    guest.call("screendump", {"filename": str(args.shell_screenshot.resolve()), "format": "png"})
                if args.usb_probe:
                    guest.call("device_add", {"driver": "usb-storage", "bus": "xhci.0", "drive": "probedisk"})
                    time.sleep(.4)
                    guest.type("usb probe\n")
                    if args.shell_screenshot:
                        time.sleep(2)
                        guest.call("screendump", {"filename": str(args.shell_screenshot.resolve()), "format": "png"})
                    try:
                        wait(f"USB storage: 2048 sectors, LBA 0 read checksum {fnv(usb_before[:512]):08x}")
                    except AssertionError:
                        if args.shell_screenshot:
                            guest.call("screendump", {"filename": str(args.shell_screenshot.resolve()), "format": "png"})
                        raise
                    print("PASS UEFI Live USB handoff build reads a second USB disk")
                if args.mount_boot_usb:
                    guest.type("usb mount\n")
                    guest.type("usb probe\n")
                    wait(f"USB storage session: port 1, {len(before)//512} sectors, available.")
                    guest.type("usb unmount\n")
                    print("PASS UEFI Live boot stick exposes mounted FAT16 storage")
                if args.configure_live_display:
                    assert args.resolution == "1920x1080"
                    guest.type("display 1280x1024\n")
                    guest.type("uiscale 125\n")
                    guest.type("desktop\n")
                    wait("Display: centered 1280x1024 desktop in 1920x1080 UEFI output")
                    wait("Display: active 1280x1024, scale 125%")
                    guest.key("esc")
                    time.sleep(.3)
                    print("PASS Live desktop resolution and scale changes within the firmware framebuffer")
                guest.type("shutdown\n")
                wait("Power: disks synchronized")
                assert guest.process.wait(timeout=15) == 0, "UEFI shutdown did not power off"
                print("PASS physical shell and ACPI power-off")
        finally:
            guest.close()
        assert image.read_bytes() == before
        assert usb_data.read_bytes() == usb_before
    print("PASS x64 UEFI USB boot, GOP desktop, bundled Hardware app and unchanged boot image")


if __name__ == "__main__":
    main()
