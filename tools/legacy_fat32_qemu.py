"""Install Legacy BIOS Xinyi on a disposable SATA disk larger than 2 GiB."""
import argparse
from pathlib import Path
import shutil
import struct
import tempfile
import time

from gpt_install_qemu import wait
from smoke import Guest, ROOT


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--installer", type=Path, required=True)
    parser.add_argument("--combined", action="store_true", help="Enter setup via the Live/Installer menu")
    args = parser.parse_args()
    qemu = shutil.which("qemu-system-i386") or r"C:\Program Files\qemu\qemu-system-i386.exe"
    with tempfile.TemporaryDirectory(dir=ROOT/"target") as tmp:
        work = Path(tmp)
        usb = work/"setup.img"
        source = args.installer.read_bytes()
        usb.write_bytes(source)
        image = work/"sata.img"
        sectors = 3*1024*1024*1024//512
        with image.open("xb") as disk:
            disk.truncate(sectors*512)
        for reinstall in (False, True):
            guest = Guest(qemu, None, work, disk=image, boot_message=None, extra_args=[
                "-machine", "q35", "-device", "qemu-xhci,id=xhci",
                "-drive", f"if=none,id=stick,format=raw,file={usb.as_posix()}",
                "-device", "usb-storage,bus=xhci.0,drive=stick,bootindex=1",
            ])
            try:
                if args.combined:
                    wait(work, "Boot media: startup menu ready")
                    guest.key("i")
                wait(work, "Setup: drive selection ready")
                guest.key("ret")
                wait(work, "Setup: boot method ready")
                guest.key("b")
                wait(work, "Setup: Legacy BIOS filesystem ready")
                guest.key("f")
                wait(work, "Setup: review ready", 120)
                if not reinstall:
                    with image.open("rb") as disk:
                        assert disk.read(2*1024*1024) == bytes(2*1024*1024)
                    guest.key("esc")
                    guest.key("f")
                if not reinstall:
                    # Returning from review must require a fresh confirmation.
                    end = time.monotonic()+120
                    while (work/"debug.log").read_text().count("Setup: review ready") != 2:
                        assert time.monotonic() < end
                        time.sleep(.15)
                guest.key("i")
                wait(work, "Setup: installation complete", 180)
            finally:
                guest.close()
            with image.open("rb") as disk:
                mbr = disk.read(512)
                assert mbr[450] == 0x0c
                start, size = struct.unpack_from("<II", mbr, 454)
                assert start == 2048 and size == sectors-start-33
                disk.seek(start*512)
                boot = disk.read(512)
                assert struct.unpack_from("<I", boot, 32)[0] == size and boot[82:90] == b"FAT32   "
            guest = Guest(qemu, None, work, disk=image, extra_args=["-machine", "q35"])
            try:
                assert "Selected: AHCI" in guest.command("disk", "Read sector 0 successfully")
                guest.command("apps", "HARDWARE.BIN")
                if not reinstall:
                    guest.command("touch KEEP.TXT", "Created:")
                    guest.command("write KEEP.TXT persistent", "Wrote")
                guest.command("cat KEEP.TXT", "\npersistent\n")
            finally:
                guest.close()
        assert usb.read_bytes() == source
    print("PASS 3 GiB Legacy BIOS FAT32 install, SATA boot, persistent writes and data-preserving reinstall")


if __name__ == "__main__":
    main()
