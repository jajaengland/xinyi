"""Test writable FAT32 on a disposable MBR SATA disk in QEMU."""
import argparse
from pathlib import Path
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import time

from folders_qemu import inspect_tree
from smoke import Guest, ROOT


def fixture(image, source, full=False, apps=True, extra_files=None):
    files = inspect_tree(source, 2048)[0] if apps else {}
    if extra_files:
        files.update(extra_files)
    files["DOCS/HELLO.TXT"] = b"FAT32 sample file\n" + b"z" * 620
    folders = {"": {}}
    for path, data in files.items():
        parts = path.split("/")
        for i, part in enumerate(parts[:-1]):
            parent, folder = "/".join(parts[:i]), "/".join(parts[:i+1])
            folders.setdefault(folder, {})
            folders[parent][part] = folder
        folders["/".join(parts[:-1])][parts[-1]] = data
    start, total, reserved, spf = 2048, 69632, 32, 544
    data_lba = start + reserved + spf * 2
    disk = bytearray((start + total) * 512)
    disk[510:512] = b"\x55\xaa"
    disk[450] = 0x0c
    struct.pack_into("<II", disk, 454, start, total)
    boot = memoryview(disk)[start*512:(start+1)*512]
    boot[:3] = b"\xeb\x58\x90"
    struct.pack_into("<HBHB", boot, 11, 512, 1, reserved, 2)
    boot[21] = 0xf8
    struct.pack_into("<III", boot, 28, start, total, spf)
    struct.pack_into("<I", boot, 44, 65538)
    boot[510:512] = b"\x55\xaa"
    fat = bytearray(spf*512)
    struct.pack_into("<II", fat, 0, 0x0ffffff8, 0x0fffffff)
    current = 2

    def store(payload, root=False):
        nonlocal current
        count = (len(payload) + 511) // 512
        if count == 0:
            return 0
        first = 65538 if root else current
        if not root:
            current += count * 2
        step = 1 if root else 2
        for i in range(count):
            cluster = first + i * step
            struct.pack_into("<I", fat, cluster*4, cluster + step if i+1 < count else 0x0fffffff)
            offset = (data_lba+cluster-2)*512
            chunk = payload[i*512:(i+1)*512]
            disk[offset:offset+len(chunk)] = chunk
        return first

    addresses = {}
    for folder, entries in reversed(list(folders.items())):
        directory = bytearray()
        for name, content in entries.items():
            is_dir = isinstance(content, str)
            cluster = addresses[content] if is_dir else store(content)
            base, _, ext = name.partition(".")
            entry = bytearray(32)
            entry[:11] = f"{base:8}{ext:3}".encode("ascii")
            entry[11] = 16 if is_dir else 32
            struct.pack_into("<H", entry, 20, cluster >> 16)
            struct.pack_into("<HI", entry, 26, cluster & 0xffff, 0 if is_dir else len(content))
            directory.extend(entry)
        addresses[folder] = store(directory+b"\0"*32, root=not folder)

    if full:
        for cluster in range(2, total-reserved-2*spf+2):
            if struct.unpack_from("<I", fat, cluster*4)[0] == 0:
                struct.pack_into("<I", fat, cluster*4, 0x0fffffff)
    for copy in range(2):
        offset = (start+reserved+copy*spf)*512
        disk[offset:offset+len(fat)] = fat
    image.write_bytes(disk)


def append_fat32_partition(disk: Path, source: Path):
    """Append a fixture's FAT32 partition into a free primary MBR slot."""
    data = bytearray(disk.read_bytes())
    other = source.read_bytes()
    old_start, sectors = struct.unpack_from("<II", other, 454)
    offset = next(at for at in range(446, 510, 16) if not data[at + 4])
    start = len(data) // 512
    data[offset + 4] = 0x0c
    struct.pack_into("<II", data, offset + 8, start, sectors)
    data.extend(other[old_start * 512:(old_start + sectors) * 512])
    struct.pack_into("<I", data, start * 512 + 28, start)
    # The standard fixture has no active backup BPB or FSInfo sectors.
    disk.write_bytes(data)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kernel", type=Path, required=True)
    parser.add_argument("--apps-disk", type=Path, required=True)
    args = parser.parse_args()
    qemu = shutil.which("qemu-system-i386") or r"C:\Program Files\qemu\qemu-system-i386.exe"
    with tempfile.TemporaryDirectory(dir=ROOT/"target") as tmp:
        work = Path(tmp)
        image = work/"fat32.img"
        helper = work / "rcheck.bin"
        subprocess.run([sys.executable, str(ROOT / "tools/build_program.py"),
                        str(ROOT / "programs/trash_check/main.rs"), "--output", str(helper)], check=True)
        fixture(image, args.apps_disk, extra_files={"APPS/RCHECK.BIN": helper.read_bytes()})
        guest = Guest(qemu, args.kernel.resolve(), work, disk=image, extra_args=["-machine", "q35"])
        try:
            guest.command("disks", "FAT32")
            guest.command("use 1", "FAT32 file writes enabled")
            guest.command("run /apps/rcheck.bin fatpurge", "FAT32 purge checks passed!")
            guest.command("ls /docs", "HELLO.TXT")
            guest.command("cat /docs/hello.txt", "FAT32 sample file")
            guest.command("touch scratch.txt", "Created:")
            guest.command("delete scratch.txt", "Deleted:")
            guest.command("cd /docs", "xinyi:/DOCS>")
            guest.type("desktop\n")
            def wait(needle):
                limit = time.monotonic()+15
                while needle not in (work/"debug.log").read_text(errors="replace"):
                    assert time.monotonic()<limit, (work/"debug.log").read_text()[-2000:]
                    time.sleep(.1)
            time.sleep(.4)
            guest.key("ctrl-esc")
            guest.type("files\n")
            wait("Multiwindow: open")
            time.sleep(.5)
            # Files selects the first row. The only entry is HELLO.TXT.
            log = work/"debug.log"
            before_open = len(log.read_text(errors="replace"))
            guest.key("ret")
            wait("/APPS/NOTEPAD/NOTEPAD.BIN")
            deadline = time.monotonic() + 15
            while not (window := re.search(r"Multiwindow: open pid=(\d+)", log.read_text(errors="replace")[before_open:])):
                assert time.monotonic() < deadline, "Notepad did not open"
                time.sleep(.1)
            guest.key("ctrl-home")
            guest.type("updated ")
            guest.key("ctrl-s")
            wait("Saved")
            guest.dismiss_dialogs(int(window[1]))
            guest.key("ctrl-q")
            time.sleep(.5)
            guest.key("f2")
            guest.type("renamed.txt\n")
            wait("Renamed.")
        finally:
            guest.close()
        guest = Guest(qemu, args.kernel.resolve(), work, disk=image, extra_args=["-machine", "q35"])
        try:
            guest.command("cat /docs/renamed.txt", "updated FAT32 sample file")
            guest.command("cat /docs/hello.txt", "not found")
        finally:
            guest.close()
        data = image.read_bytes()
        fat = (2048+32)*512
        stride = 544*512
        assert data[fat:fat+stride] == data[fat+stride:fat+2*stride]
        fixture(image, args.apps_disk, full=True)
        before = image.read_bytes()
        guest = Guest(qemu, args.kernel.resolve(), work, disk=image, extra_args=["-machine", "q35"])
        try:
            guest.command("write /docs/hello.txt overwrite", "filesystem is full")
            guest.command("cat /docs/hello.txt", "FAT32 sample file")
        finally:
            guest.close()
        assert image.read_bytes() == before
    print("PASS FAT32 SATA file creation/deletion, Notepad save, Files rename, cold persistence, mirrored FAT and full-volume preservation")


if __name__ == "__main__":
    main()
