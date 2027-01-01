"""Install from BIOS USB onto chosen GPT partitions and cold boot via UEFI."""
import argparse
from pathlib import Path
import shutil
import struct
import zlib
import tempfile
import time

from build_uefi_usb import build
from gpt_qemu import gpt_image
from smoke import Guest, ROOT


def wait(work, message, timeout=30):
    deadline = time.monotonic() + timeout
    while message not in (work / "debug.log").read_text(errors="replace"):
        log = (work / "debug.log").read_text(errors="replace")
        assert not any(f"Setup: {mode} installation failed:" in log for mode in ("GPT", "Legacy BIOS")) and time.monotonic() < deadline, log[-3000:]
        time.sleep(.1)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for option in ("installer", "qemu", "firmware", "vars"):
        parser.add_argument("--" + option, type=Path, required=True)
    parser.add_argument("--legacy", action="store_true", help="Select the Legacy BIOS install method")
    parser.add_argument("--fresh", action="store_true", help="Replace an existing legacy MBR with a fresh GPT")
    parser.add_argument("--combined", action="store_true", help="Boot the installer from the combined USB menu")
    parser.add_argument("--screenshot", type=Path, help="Capture the install screen after confirming")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(dir=ROOT / "target") as tmp:
        work = Path(tmp)
        usb = work / "installer.img"
        shutil.copyfile(args.installer, usb)
        usb_before = usb.read_bytes()
        image = work / "system.img"
        if args.fresh or args.legacy:
            with image.open("xb") as stream:
                if args.fresh:
                    stream.write(usb_before)
                stream.truncate(128 * 1024 * 1024)
                stream.seek(440)
                stream.write(b"OLD!")
            before = image.read_bytes()
        else:
            before = gpt_image(image, None, esp=build(b"", empty=True), apps=False)
        trace = ["-d", "int,cpu_reset", "-D", str(args.screenshot.with_suffix(".log").resolve())] if args.screenshot else []
        firmware = []
        if args.combined and not args.legacy:
            variables = work / "setup-vars.fd"
            shutil.copyfile(args.vars, variables)
            firmware = ["-drive", f"if=pflash,format=raw,readonly=on,file={args.firmware.as_posix()}",
                        "-drive", f"if=pflash,format=raw,file={variables.as_posix()}"]
        guest = Guest(str(args.qemu), None, work, disk=image, boot_message=None, memory_mib=256,
                      extra_args=["-machine", "q35", "-cpu", "max", "-device", "qemu-xhci,id=xhci",
                                  "-drive", f"if=none,id=stick,format=raw,file={usb.as_posix()}",
                                  "-device", "usb-storage,bus=xhci.0,drive=stick,bootindex=1", *firmware, *trace])
        try:
            if args.combined:
                wait(work, "Boot media: startup menu ready")
                guest.key("i")
            wait(work, "Setup: drive selection ready")
            guest.key("ret")
            wait(work, "Setup: boot method ready")
            assert image.read_bytes() == before
            if args.legacy:
                guest.key("b")
                wait(work, "Setup: Legacy BIOS filesystem ready")
                guest.key("b")
                wait(work, "Setup: review ready", 120)
                assert image.read_bytes() == before
                # Setup drains keys typed during legacy staging before showing confirmation.
                time.sleep(.25)
            elif args.fresh:
                guest.key("u")
                wait(work, "Setup: whole-disk GPT review ready")
                guest.key("esc")
                assert image.read_bytes() == before
                guest.key("u")
                time.sleep(.4)
            else:
                guest.key("u")
                wait(work, "Setup: GPT partitions ready")
                guest.key("down")
                guest.key("ret")
                wait(work, "Setup: selected GPT partition 2 preview ready")
                assert image.read_bytes() == before
                guest.key("esc")
                assert image.read_bytes() == before
                guest.key("ret")
                time.sleep(.6)
            guest.key("i")
            if args.screenshot:
                time.sleep(2)
                guest.call("screendump", {"filename": str(args.screenshot.resolve()), "format": "png"})
            wait(work, "Setup: installation complete" if args.legacy else "Setup: GPT installation complete", 180)
        finally:
            guest.close()
        if args.legacy:
            assert image.read_bytes()[450] in (4, 6, 14)
            guest = Guest(str(args.qemu), None, work, disk=image, extra_args=["-machine", "q35"])
            try:
                guest.command("apps", "HARDWARE.BIN")
            finally:
                guest.close()
            assert usb.read_bytes() == usb_before
            print("PASS explicit Legacy BIOS selection, FAT16 install and SATA cold boot")
            return
        installed = image.read_bytes()
        if args.fresh:
            assert installed[450] == 0xee
            last = len(installed)//512 - 1
            for lba in (1, last):
                header = bytearray(installed[lba*512:(lba+1)*512])
                assert header[:8] == b"EFI PART"
                expected, = struct.unpack_from("<I", header, 16)
                header[16:20] = bytes(4)
                assert zlib.crc32(header[:92]) == expected
                entries, = struct.unpack_from("<Q", header, 72)
                expected, = struct.unpack_from("<I", header, 88)
                assert zlib.crc32(installed[entries*512:(entries+32)*512]) == expected
            prefix = 133120*512
            assert b"BOOTX64 EFI" in installed[2048*512:prefix]
        else:
            assert installed[:2048*512] == before[:2048*512], "GPT or sibling partition changed"
            assert installed[-64*512:] == before[-64*512:], "Backup GPT changed"
            prefix = 65536*512
            assert b"BOOTX64 EFI" in installed[2048*512:prefix]
            assert b"FAT32 sample file" in installed[prefix:]
        assert usb.read_bytes() == usb_before
        variables = work / "vars.fd"
        shutil.copyfile(args.vars, variables)
        guest = Guest(str(args.qemu), None, work, disk=image, boot_message=None, memory_mib=256,
                      extra_args=["-machine", "q35", "-cpu", "max", "-drive",
                                  f"if=pflash,format=raw,readonly=on,file={args.firmware.as_posix()}",
                                  "-drive", f"if=pflash,format=raw,file={variables.as_posix()}"])
        try:
            wait(work, "UEFI: persistent FAT32 system volume ready")
            wait(work, "Desktop scheduler: ready")
            guest.key("ctrl-esc")
            guest.type("hardware\n")
            wait(work, "client=600x400")
        finally:
            guest.close()
        cold_boot = image.read_bytes()
        assert cold_boot[:prefix] == installed[:prefix], "EFI, GPT or sibling partition changed on boot"
        assert cold_boot[-33*512:] == installed[-33*512:], "Backup GPT changed on boot"
    if args.fresh:
        print("PASS whole-disk MBR to GPT install, FAT32 volumes, both GPT checksums, cold UEFI boot and bundled app launch")
    else:
        print("PASS selected GPT install, preserved sibling and GPT, cold UEFI SATA boot, and bundled app launch")


if __name__ == "__main__":
    main()
