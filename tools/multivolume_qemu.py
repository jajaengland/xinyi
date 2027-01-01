"""Verify simultaneous system and secondary SATA volumes in Files."""
import argparse
from pathlib import Path
import shutil
import struct
import tempfile

from fat32_qemu import append_fat32_partition, fixture
from gpt_install_qemu import wait
from gpt_qemu import write_gpt_tables
from seed_apps import seed_apps
from smoke import Guest, ROOT


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kernel", type=Path, required=True)
    parser.add_argument("--package", type=Path, required=True)
    parser.add_argument("--gpt", action="store_true", help="Use a GPT secondary disk instead of MBR")
    parser.add_argument("--system-partitions", action="store_true", help="Add a data partition alongside the BIOS system partition")
    args = parser.parse_args()
    qemu = shutil.which("qemu-system-i386") or r"C:\Program Files\qemu\qemu-system-i386.exe"
    with tempfile.TemporaryDirectory(dir=ROOT/"target") as tmp:
        work = Path(tmp)
        system = work/"system.img"
        secondary = work/"secondary.img"
        fixture(secondary, None, apps=False)
        extra = work/"partition.img"
        fixture(extra, None, apps=False, extra_files={"SECOND.TXT": b"second SATA partition"})
        append_fat32_partition(secondary, extra)
        if args.gpt:
            image = bytearray(secondary.read_bytes())
            partitions = [("c12a7328-f81f-11d2-ba4b-00a0c93ec93b", 40, 2047)]
            for offset in (454, 470):
                start, sectors = struct.unpack_from("<II", image, offset)
                partitions.append(("ebd0a0a2-b9e5-4433-87c0-68b6b72699c7", start, start + sectors - 1))
            write_gpt_tables(image, partitions)
            secondary.write_bytes(image)
        before = secondary.read_bytes()
        with system.open("xb") as stream:
            stream.truncate(16*1024*1024)
        guest = Guest(qemu, args.kernel.resolve(), work, disk=system)
        try:
            guest.command("install", "To install, enter: install confirm")
            guest.type("install confirm\n")
            guest.wait_for("Installation complete:", timeout=45)
        finally:
            guest.close()
        seed_apps(system, args.package)
        if args.system_partitions:
            sibling = work/"sibling.img"
            fixture(sibling, None, apps=False, extra_files={"SIBLING.TXT": b"same disk as Xinyi"})
            sibling_start = system.stat().st_size
            append_fat32_partition(system, sibling)
            sibling_before = system.read_bytes()[sibling_start:]
        guest = Guest(qemu, None, work, disk=system, extra_args=[
            "-machine", "q35",
            "-drive", f"if=ide,index=1,format=raw,file={secondary.as_posix()}",
        ])
        try:
            guest.command("ls /", "VOLUMES")
            guest.command("ls /volumes", "DRIVE2")
            assert "DRIVE1" not in guest.screen(), "System drive exposed as a secondary drive"
            if args.system_partitions:
                guest.command("volumes", "D:  D02P02")
                assert "B:  SYSP02" in guest.screen()
                guest.command("cat B:/SIBLING.TXT", "same disk as Xinyi")
                guest.command("touch B:/DENY.TXT", "read-only")
                guest.command("cat A:/SIBLING.TXT", "file not found")
                guest.command("cat B:/APPS/HELLO/HELLO.BIN", "file not found")
            else:
                guest.command("volumes", "C:  D02P02")
            first, second = ("C", "D") if args.system_partitions else ("B", "C")
            guest.command("cat /volumes/drive2/docs/hello.txt", "FAT32 sample file")
            guest.command(f"cat {second}:/SECOND.TXT", "second SATA partition")
            guest.command(f"cat {first}:/SECOND.TXT", "file not found")
            guest.command("touch /volumes/drive2/new.txt", "read-only")
            guest.command(f"touch {second}:/NEW.TXT", "read-only")
            guest.command("touch /PRIMARY.TXT", "Created:")
            guest.command("write /PRIMARY.TXT retained", "Wrote")
            guest.command(f"cd {second}:/DOCS", "xinyi:/VOLUMES/D02P02/DOCS>")
            guest.command("cat hello.txt", "FAT32 sample file")
            guest.command("cat /PRIMARY.TXT", "\nretained\n")
            guest.type("desktop\n")
            wait(work, "Desktop scheduler: ready")
            guest.key("ctrl-esc")
            guest.type("files\n")
            wait(work, "Multiwindow: open")
            guest.key("ret")
            wait(work, "/APPS/NOTEPAD/NOTEPAD.BIN")
            wait(work, "Multiwindow: open pid=2")
        finally:
            guest.close()
        assert secondary.read_bytes() == before
        if args.system_partitions:
            assert system.read_bytes()[sibling_start:] == sibling_before
    layout = "GPT" if args.gpt else "MBR"
    print(f"PASS FAT16 system alongside two read-only {layout} SATA partitions, distinct drive letters, Files and Notepad access")


if __name__ == "__main__":
    main()
