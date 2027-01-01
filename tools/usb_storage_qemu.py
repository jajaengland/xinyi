"""Read and copy files from a removable xHCI drive without writing to it."""
import argparse
from pathlib import Path
import shutil
import tempfile
import time

from fat32_qemu import append_fat32_partition, fixture
from gpt_install_qemu import wait
from seed_apps import inspect_tree
from smoke import Guest, ROOT


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kernel", type=Path, required=True)
    parser.add_argument("--system", type=Path, required=True)
    parser.add_argument("--automatic", action="store_true")
    parser.add_argument("--probe-two", action="store_true", help="Probe two disks on one controller")
    parser.add_argument("--two-disks", action="store_true", help="Keep a second disk mounted during the unplug test")
    parser.add_argument("--interrupt-copy", action="store_true", help="Unplug the USB disk during a Files copy")
    parser.add_argument("--multiple", action="store_true", help="Copy from a second partition on the same stick")
    args = parser.parse_args()
    if args.probe_two and args.automatic:
        parser.error("--probe-two uses the physical shell diagnostic")
    if args.two_disks and not (args.automatic and args.interrupt_copy and not args.multiple):
        parser.error("--two-disks requires --automatic --interrupt-copy")
    qemu = shutil.which("qemu-system-i386") or r"C:\Program Files\qemu\qemu-system-i386.exe"
    with tempfile.TemporaryDirectory(dir=ROOT / "target") as temp:
        work = Path(temp)
        system = work / "system.img"
        system.write_bytes(args.system.read_bytes()[:16 * 1024 * 1024])
        stick = work / "usb.img"
        payload = bytes(range(256)) * 2120  # 530 KiB wraps the input ring with 4 KiB reads.
        if args.multiple:
            fixture(stick, None, apps=False, extra_files={"FIRST.TXT": b"first USB partition"})
            second = work / "second.img"
            fixture(second, None, apps=False, extra_files={"BIG.BIN": payload})
            append_fat32_partition(stick, second)
        else:
            fixture(stick, None, apps=False, extra_files={"BIG.BIN": payload})
        source = stick.read_bytes()
        second_stick = work / "usb2.img"
        if args.probe_two or args.two_disks:
            fixture(second_stick, None, apps=False, extra_files={"SECOND.TXT": b"second USB disk"})
        guest = Guest(qemu, args.kernel.resolve(), work, disk=system, extra_args=[
            "-machine", "q35", "-device", "qemu-xhci,id=xhci",
            "-blockdev", f"driver=file,node-name=usbfile,filename={stick.as_posix()}",
            "-blockdev", "driver=raw,file=usbfile,node-name=usbdrive",
            *([] if args.automatic else ["-device", "usb-storage,bus=xhci.0,port=2,drive=usbdrive,id=stick"]),
            *([
                "-blockdev", f"driver=file,node-name=usbfile2,filename={second_stick.as_posix()}",
                "-blockdev", "driver=raw,file=usbfile2,node-name=usbdrive2",
                *(["-device", "usb-storage,bus=xhci.0,port=3,drive=usbdrive2,id=stick2"] if args.probe_two else []),
            ] if args.probe_two or args.two_disks else []),
        ])
        try:
            # Keep both xHCI slots live during the diagnostic. Reading the first
            # disk again catches context or ring memory reused by the second.
            if args.probe_two:
                screen = guest.command("usb probe", "USB probe complete.")
                assert "USB storage: first disk still readable after probing another disk" in screen, screen
                print("PASS two simultaneous USB slots and first-disk reread")
                return
            if not args.automatic:
                guest.command("usb mount", "USB storage mounted read-only at /VOLUMES/USB.")
                guest.command("ls /volumes", "USB")
                guest.command("cat /volumes/usb/docs/hello.txt", "FAT32 sample file")
                guest.command("touch /volumes/usb/deny.txt", "read-only")
            guest.type("desktop\n")
            wait(work, "Desktop scheduler: ready")
            guest.key("ctrl-esc")
            guest.type("files\n")
            wait(work, "Multiwindow: open")
            time.sleep(.5)
            if args.automatic:
                add_stick = lambda: guest.call("device_add", {
                    "driver": "usb-storage", "bus": "xhci.0", "port": "2", "drive": "usbdrive", "id": "stick",
                })
                add_stick()
                wait(work, "USB storage: automatically mounted")
                guest.call("device_del", {"id": "stick"})
                wait(work, "USB storage: automatically detached")
                add_stick()
                deadline = time.monotonic() + 15
                while (work / "debug.log").read_text().count("USB storage: automatically mounted") < 2:
                    assert time.monotonic() < deadline, (work / "debug.log").read_text()[-2500:]
                    time.sleep(.12)
                time.sleep(.5)
            if args.automatic:
                # Exercise the captured Apps-menu button with Files still open.
                guest.key("ctrl-esc")
                screen = work / "desktop.ppm"
                guest.call("screendump", {"filename": str(screen)})
                with screen.open("rb") as ppm:
                    assert ppm.readline().strip() == b"P6"
                    _, height = map(int, ppm.readline().split())
                taskbar = (height - 56) // 16 * 16
                x, y = 400, 300  # Initial pointer position at 100% scale.
                target = (184, taskbar - 464 + 26)
                while (x, y) != target:
                    dx = max(-60, min(60, target[0] - x))
                    dy = max(-60, min(60, target[1] - y))
                    guest.call("input-send-event", {"events": [
                        {"type": "rel", "data": {"axis": "x", "value": dx}},
                        {"type": "rel", "data": {"axis": "y", "value": dy}},
                    ]})
                    x += dx
                    y += dy
                    time.sleep(.04)
                for down in (True, False):
                    guest.call("input-send-event", {"events": [
                        {"type": "btn", "data": {"button": "left", "down": down}},
                    ]})
                    time.sleep(.10)
                wait(work, "USB storage: ejected")
                time.sleep(3)
                assert (work / "debug.log").read_text().count("USB storage: automatically mounted") == 2
                guest.call("device_del", {"id": "stick"})
                time.sleep(1.2)
                add_stick()
                deadline = time.monotonic() + 15
                while (work / "debug.log").read_text().count("USB storage: automatically mounted") < 3:
                    assert time.monotonic() < deadline, (work / "debug.log").read_text()[-2500:]
                    time.sleep(.12)
                guest.key("esc")
            # Reverse-tab from the file list to Drives, then open USB.
            for key in ("shift-tab", "end", "ret", "right"):
                guest.key(key)
                time.sleep(.14)
            guest.key("backspace")  # A drive root has no parent in Files.
            guest.key("home")  # BIG.BIN is the first entry in this fixture.
            guest.key("ctrl-c")
            for key in ("shift-tab", "home", "ret", "right"):
                guest.key(key)
                time.sleep(.14)
            if args.two_disks:
                log = work / "debug.log"
                before_mount = log.stat().st_size
                guest.call("device_add", {"driver": "usb-storage", "bus": "xhci.0",
                                          "port": "3", "drive": "usbdrive2", "id": "stick2"})
                deadline = time.monotonic() + 20
                while b"USB storage: automatically mounted" not in log.read_bytes()[before_mount:]:
                    assert time.monotonic() < deadline, "Second disk never mounted"
                    time.sleep(.05)
            copy_started = time.monotonic()
            log = work / "debug.log"
            before_copy = log.stat().st_size
            if args.interrupt_copy:
                assert not guest.call("human-monitor-command", {"command-line": "sendkey ctrl-v 20"})
                deadline = time.monotonic() + 15
                while b"Storage: reading copy source from secondary volume" not in log.read_bytes()[before_copy:]:
                    assert time.monotonic() < deadline, "Files never started the copy"
                    time.sleep(.002)
                guest.call("device_del", {"id": "stick"})
                wait(work, "Drive is no longer available.")
                deadline = time.monotonic() + 15
                while b"USB storage: automatically detached" not in log.read_bytes()[before_copy:]:
                    assert time.monotonic() < deadline, "Files never saw the drive detach"
                    time.sleep(.05)
                assert "BIG.BIN" not in inspect_tree(system, 2048)[0]
                guest.dismiss_dialogs(1)
                if args.two_disks:
                    guest.key("ctrl-alt-k")
                    wait(work, "Scheduler: forced exit pid=1")
                    deadline = time.monotonic() + 20
                    while "xinyi:/" not in guest.screen():
                        assert time.monotonic() < deadline, "Desktop did not return to the console"
                        guest.key("esc")
                        time.sleep(.25)
                    guest.command("volumes", "C:  USB2")
                    guest.command(r"cat B:\SECOND.TXT", "file not found")
                    guest.command(r"cat C:\SECOND.TXT", "second USB disk")
                    guest.command("usb eject C:", "USB disk ejected.")
                    guest.command(r"cat C:\SECOND.TXT", "file not found")
                    assert stick.read_bytes() == source
                    print("PASS two mounted USB drives, no partial copy, and surviving disk still readable")
                    return
                before_mount = log.stat().st_size
                guest.call("device_add", {"driver": "usb-storage", "bus": "xhci.0",
                                          "port": "2", "drive": "usbdrive", "id": "stick"})
                deadline = time.monotonic() + 20
                while b"USB storage: automatically mounted" not in log.read_bytes()[before_mount:]:
                    assert time.monotonic() < deadline, "USB did not remount after copy interruption"
                    time.sleep(.05)
                assert "BIG.BIN" not in inspect_tree(system, 2048)[0]
                assert stick.read_bytes() == source
                print("PASS USB removal during Files copy, unchanged source, no partial destination, remount")
                return
            else:
                guest.key("ctrl-v")
                wait(work, "Paste complete.", timeout=90)
                print(f"Copied {len(payload) // 1024} KiB in {time.monotonic() - copy_started:.1f}s")
                guest.dismiss_dialogs(1)
                before_detach = log.read_bytes().count(b"USB storage: automatically detached")
                guest.call("device_del", {"id": "stick"})
                deadline = time.monotonic() + 15
                while log.read_bytes().count(b"USB storage: automatically detached") == before_detach:
                    assert time.monotonic() < deadline, "Files never saw the drive detach"
                    time.sleep(.05)
            guest.key("ctrl-alt-k")
            wait(work, "Scheduler: forced exit pid=1")
            deadline = time.monotonic() + 15
            while "xinyi:/" not in guest.screen():
                assert time.monotonic() < deadline, "Desktop did not return to the console"
                guest.key("esc")
                time.sleep(.25)
            guest.command("cat /volumes/usb/docs/hello.txt", "file not found")
            if args.multiple:
                guest.command("cat /volumes/usb2/docs/hello.txt", "file not found")
            guest.call("device_add", {"driver": "usb-storage", "bus": "xhci.0",
                                      "port": "2", "drive": "usbdrive", "id": "stick"})
            time.sleep(.4)
            guest.command("usb mount", "USB storage mounted read-only at /VOLUMES/USB.")
            guest.command("cat /volumes/usb/docs/hello.txt", "FAT32 sample file")
            if args.multiple:
                guest.command("cat /volumes/usb/first.txt", "first USB partition")
                guest.command("cat /volumes/usb2/docs/hello.txt", "FAT32 sample file")
                guest.command("volumes", "C:  USB2")
                guest.command(r"cat b:\first.txt", "first USB partition")
                guest.command(r"cat C:\..\DOCS\HELLO.TXT", "FAT32 sample file")
                guest.command(r"cd C:\DOCS", "xinyi:/VOLUMES/USB2/DOCS>")
                guest.command("cat HELLO.TXT", "FAT32 sample file")
                guest.command(r"touch C:\DENY.TXT", "read-only")
                guest.command("cd A:", "xinyi:/>")
                guest.command("ls Z:\\", "file not found")
            guest.command("usb unmount", "USB storage detached.")
        except Exception:
            print(guest.call("human-monitor-command", {"command-line": "info registers"}))
            shutil.copyfile(work / "debug.log", ROOT / "target/usb-storage-qemu-failure.log")
            raise
        finally:
            guest.close()
        assert stick.read_bytes() == source
        files, _ = inspect_tree(system, 2048)
        assert files["BIG.BIN"] == payload
    print("PASS read-only USB FAT32, Files copy, ring wrap, disconnect, remount and unchanged USB bytes")
    if args.automatic:
        print("PASS desktop eject, suppression while connected, and automatic mount after reinsertion")
    if args.multiple:
        print("PASS two partitions on one USB device, including copying from its second partition")


if __name__ == "__main__":
    main()
