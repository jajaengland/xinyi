"""Verify read-only GPT FAT32 discovery using a disposable QEMU SATA disk."""
import argparse
from pathlib import Path
import shutil
import struct
import tempfile
import time
import uuid
import zlib

from fat32_qemu import fixture
from smoke import Guest, ROOT


def gpt_image(path, source, esp=None, apps=True):
    fixture(path, source, apps=apps)
    image = bytearray(path.read_bytes())
    start, size = struct.unpack_from("<II", image, 454)
    if esp is not None:
        # Keep the EFI volume at the same LBA used in its FAT boot record.
        new_start = len(esp) // 512
        data = image[start*512:]
        image = bytearray(esp) + data
        start = new_start
        struct.pack_into("<I", image, start*512 + 28, start)
    partitions = [
        ("c12a7328-f81f-11d2-ba4b-00a0c93ec93b", 40, 2047) if esp is None
        else ("c12a7328-f81f-11d2-ba4b-00a0c93ec93b", 2048, start-1),
        ("ebd0a0a2-b9e5-4433-87c0-68b6b72699c7", start, start + size - 1),
    ]
    if esp is None:
        image[40 * 512:41 * 512] = b"ESP!" * 128
    if not apps:
        partitions.append(("ebd0a0a2-b9e5-4433-87c0-68b6b72699c7", 40, 2047))
        image[40*512:41*512] = b"KEEP" * 128
    write_gpt_tables(image, partitions)
    path.write_bytes(image)
    return bytes(image)


def write_gpt_tables(image, partitions):
    image.extend(bytes(64 * 512))
    last = len(image) // 512 - 1
    image[446:510] = bytes(64)
    image[450] = 0xee
    struct.pack_into("<II", image, 454, 1, last)
    table = bytearray(128 * 128)
    for i, (kind, first, end) in enumerate(partitions):
        struct.pack_into("<16s16sQQ", table, i * 128, uuid.UUID(kind).bytes_le,
                         uuid.UUID(int=i+1).bytes_le, first, end)
    for current, alternate, entries in [(1, last, 2), (last, 1, last-32)]:
        image[entries * 512:entries * 512 + len(table)] = table
        head = bytearray(512)
        struct.pack_into("<8sIIIIQQQQ16sQIII", head, 0, b"EFI PART", 0x10000, 92, 0, 0,
                         current, alternate, 34, last-33, uuid.UUID(int=42).bytes_le, entries,
                         128, 128, zlib.crc32(table))
        struct.pack_into("<I", head, 16, zlib.crc32(head[:92]))
        image[current * 512:(current+1) * 512] = head


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kernel", type=Path, required=True)
    parser.add_argument("--apps-disk", type=Path, required=True)
    parser.add_argument("--installer", type=Path)
    parser.add_argument("--screenshot", type=Path)
    args = parser.parse_args()
    qemu = shutil.which("qemu-system-i386") or r"C:\Program Files\qemu\qemu-system-i386.exe"
    with tempfile.TemporaryDirectory(dir=ROOT / "target") as tmp:
        work = Path(tmp)
        image = work / "gpt.img"
        before = gpt_image(image, args.apps_disk)
        for corruption in (None, 512 + 16, 2 * 512 + 128 + 56):
            if corruption is not None:
                data = bytearray(before)
                data[corruption] ^= 1
                image.write_bytes(data)
            guest = Guest(qemu, args.kernel.resolve(), work, disk=image, extra_args=["-machine", "q35"])
            try:
                if corruption is None:
                    guest.command("disks", "GPT FAT32 (read-only)")
                    guest.command("use 1", "GPT FAT32 is read-only")
                    guest.command("cat /docs/hello.txt", "FAT32 sample file")
                    guest.command("write /docs/hello.txt denied", "read-only")
                    guest.command("cat /docs/hello.txt", "FAT32 sample file")
                else:
                    guest.command("disks", "unformatted/unsupported")
                    guest.command("use 1", "invalid FAT chain or inconsistent metadata")
            finally:
                guest.close()
            if corruption is None:
                assert image.read_bytes() == before
        if args.installer:
            usb = work / "installer.img"
            shutil.copyfile(args.installer, usb)
            usb_before = usb.read_bytes()
            boot_usb = ["-machine", "q35", "-device", "qemu-xhci,id=xhci",
                        "-drive", f"if=none,id=stick,format=raw,file={usb.as_posix()}",
                        "-device", "usb-storage,bus=xhci.0,drive=stick,bootindex=1"]
            image.write_bytes(before)
            guest = Guest(qemu, None, work, disk=image, extra_args=boot_usb, boot_message=None)
            try:
                log = work / "debug.log"
                def wait(needle, timeout=20):
                    deadline = time.monotonic() + timeout
                    while needle not in log.read_text(errors="replace"):
                        assert time.monotonic() < deadline, log.read_text(errors="replace")[-1600:]
                        time.sleep(.1)
                wait("Setup: drive selection ready")
                guest.key("ret")
                wait("Setup: boot method ready")
                guest.key("u")
                wait("Setup: GPT partitions ready")
                guest.key("ret")  # EFI System Partition is not a data target.
                guest.key("down")
                guest.key("ret")
                wait("Setup: selected GPT partition 2 preview ready")
                guest.key("i")
                assert "Setup: review ready" not in log.read_text(errors="replace")
                assert image.read_bytes() == before
                if args.screenshot:
                    guest.call("screendump", {"filename": str(args.screenshot.resolve()), "format": "png"})
                guest.key("esc")
                guest.key("esc")
                guest.key("b")
                wait("Setup: Legacy BIOS filesystem ready")
                guest.key("b")
                wait("Setup: review ready", timeout=120)
                guest.key("esc")
                guest.key("esc")
                guest.key("esc")
                guest.key("esc")
                guest.wait_for("xinyi:/", timeout=15)
            finally:
                guest.close()
            assert image.read_bytes() == before
            assert usb.read_bytes() == usb_before
            print("PASS graphical GPT review, explicit erase preview and cancellation without disk writes")
    print("PASS GPT FAT32 read-only mount, unchanged disk, and corrupt header/table rejection")


if __name__ == "__main__":
    main()
