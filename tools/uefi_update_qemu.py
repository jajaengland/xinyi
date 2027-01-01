"""Verify safe kernel update and rollback on a disposable GPT SATA disk."""
import argparse
from pathlib import Path
import shutil
import struct

import tempfile
import time

from build_uefi_usb import build
from folders_qemu import inspect_tree
from gpt_install_qemu import wait
from gpt_qemu import gpt_image
from smoke import Guest, ROOT


def read_fat32(disk, start, path):
    boot = start * 512
    reserved = struct.unpack_from("<H", disk, boot+14)[0]
    spc, copies = disk[boot+13], disk[boot+16]
    spf, cluster = struct.unpack_from("<I4xI", disk, boot+36)
    fat = (start + reserved) * 512
    data = start + reserved + copies * spf

    def chain(cluster):
        result = bytearray()
        seen = set()
        while cluster and cluster < 0x0ffffff8:
            assert cluster >= 2 and cluster not in seen
            seen.add(cluster)
            offset = (data + (cluster-2)*spc) * 512
            result.extend(disk[offset:offset+spc*512])
            cluster = struct.unpack_from("<I", disk, fat+cluster*4)[0] & 0x0fffffff
        return result

    for part in path.split("/"):
        base, _, suffix = part.partition(".")
        raw = f"{base:8}{suffix:3}".encode("ascii")
        directory = chain(cluster)
        for offset in range(0, len(directory), 32):
            entry = directory[offset:offset+32]
            assert entry[0] != 0, f"Missing {path}"
            if entry[:11] == raw:
                high = struct.unpack_from("<H", entry, 20)[0]
                low, size = struct.unpack_from("<HI", entry, 26)
                cluster = high << 16 | low
                break
        else:
            raise AssertionError(f"Missing {path}")
    return bytes(chain(cluster)[:size])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for option in ("old-installer", "updater", "qemu", "firmware", "vars"):
        parser.add_argument("--" + option, type=Path, required=True)
    parser.add_argument("--fresh", action="store_true", help="Test the whole-disk layout with a FAT32 ESP")
    parser.add_argument("--combined", action="store_true", help="Enter the updater via the combined USB menu in UEFI mode")
    parser.add_argument("--fast-disposable", action="store_true", help="Use QEMU write-back without host flushes for the disposable test disk")
    parser.add_argument("--power-cut", choices=("backup", "apply"), help="Interrupt the update and verify rollback before retrying")
    args = parser.parse_args()
    if args.power_cut and args.fast_disposable:
        parser.error("--power-cut requires normal disk flushing")
    with tempfile.TemporaryDirectory(dir=ROOT / "target") as tmp:
        work = Path(tmp)
        image = work / "disk.img"
        if args.fresh:
            with image.open("xb") as stream:
                stream.truncate(128 * 1024 * 1024)
            original = None
        else:
            original = gpt_image(image, None, esp=build(b"", empty=True), apps=False)
        usb = work / "setup.img"
        prefix = (133120 if args.fresh else 65536) * 512
        fast_disk = ["-drive", f"if=ide,index=0,format=raw,file={image.as_posix()},cache=unsafe"] if args.fast_disposable else []

        def setup(artifact, action):
            shutil.copyfile(artifact, usb)
            source = usb.read_bytes()
            firmware = []
            combined = args.combined and action != "install"
            if combined:
                variables = work / "setup-vars.fd"
                shutil.copyfile(args.vars, variables)
                firmware = ["-drive", f"if=pflash,format=raw,readonly=on,file={args.firmware.as_posix()}",
                            "-drive", f"if=pflash,format=raw,file={variables.as_posix()}"]
            guest = Guest(str(args.qemu), None, work, disk=image, attach_disk=not fast_disk, boot_message=None, memory_mib=256,
                          extra_args=["-machine", "q35", *fast_disk, "-cpu", "max", "-device", "qemu-xhci,id=xhci",
                                      "-drive", f"if=none,id=stick,format=raw,file={usb.as_posix()}",
                                      "-device", "usb-storage,bus=xhci.0,drive=stick,bootindex=1", *firmware])
            try:
                if combined:
                    wait(work, "Boot media: startup menu ready")
                    guest.key("i")
                wait(work, "Setup: drive selection ready")
                if args.fresh and action == "install":
                    guest.key("g")
                    wait(work, "Setup: whole-disk GPT review ready")
                    guest.key("i")
                    wait(work, "Setup: GPT installation complete", 180)
                    assert usb.read_bytes() == source
                    return
                guest.key("ret")
                if action != "install":
                    wait(work, "Setup: boot method ready")
                    before_detection = image.read_bytes()
                    guest.key("u")
                wait(work, "Setup: GPT partitions ready")
                if action == "install":
                    guest.key("down")
                    guest.key("ret")
                    wait(work, "Setup: selected GPT partition 2 preview ready")
                    guest.key("i")
                    wait(work, "Setup: GPT installation complete", 180)
                else:
                    wait(work, "Setup: recognised installed Xinyi automatically")
                    wait(work, "Setup: kernel maintenance ready")
                    snapshot = image.read_bytes()
                    assert snapshot == before_detection, "Automatic detection wrote to disk"
                    updating = action in ("update", "interrupt")
                    guest.key("ret" if updating else "r")
                    wait(work, f"Setup: kernel {'update' if updating else 'rollback'} review ready")
                    assert image.read_bytes() == snapshot, "Review wrote to disk"
                    guest.key("esc")
                    wait(work, "Setup: kernel maintenance ready")
                    assert image.read_bytes() == snapshot, "Cancellation wrote to disk"
                    guest.key("ret" if updating else "r")
                    started = time.monotonic()
                    if action == "interrupt":
                        checkpoint = {
                            "backup": "Update recovery: backup staging started",
                            "apply": "Update recovery: first app change written",
                        }[args.power_cut]
                        assert not guest.call("human-monitor-command", {"command-line": "sendkey i 20"})
                        log = work / "debug.log"
                        deadline = time.monotonic() + 180
                        while checkpoint not in log.read_text(errors="replace"):
                            assert time.monotonic() < deadline, log.read_text(errors="replace")[-3000:]
                            time.sleep(.005)
                        guest.call("stop")
                        assert "Setup: kernel maintenance complete" not in (work / "debug.log").read_text()
                        guest.process.kill()
                        guest.process.wait(timeout=10)
                        result = image.read_bytes()
                        assert read_fat32(result, prefix//512, "SYSBAK/UPDATE.ID") == b"XUP1"
                        if args.power_cut == "apply":
                            assert read_fat32(result, prefix//512, "SYSBAK/PLAN.DAT").startswith(b"XUP1")
                        for path in ("PERSONAL.TXT", "APPS/EXTRA/USER.DAT"):
                            assert read_fat32(result, prefix//512, path) == read_fat32(snapshot, prefix//512, path)
                        assert usb.read_bytes() == source
                        return
                    guest.key("i")
                    wait(work, "Setup: kernel maintenance complete", 240)
                    print(f"UEFI {action} completed in {time.monotonic() - started:.1f}s", flush=True)
                    result = image.read_bytes()
                    assert result[:2048*512] == snapshot[:2048*512], "GPT or sibling was modified"
                    assert result[-33*512:] == snapshot[-33*512:], "Backup GPT was modified"
                    for path in ("PERSONAL.TXT", "APPS/EXTRA/USER.DAT"):
                        assert read_fat32(result, prefix//512, path) == read_fat32(snapshot, prefix//512, path)
                    if action == "update":
                        plan = read_fat32(result, prefix//512, "SYSBAK/PLAN.DAT")
                        assert plan[:4] == b"XUP1" and (len(plan) - 4) % 107 == 0
                        paths = {plan[i+2:i+2+plan[i+1]].decode("ascii")
                                 for i in range(4, len(plan), 107)}
                        assert "/APPS/TRASH/TRASH.BIN" in paths
                        candidates = inspect_tree(args.updater, 2048)[0]
                        identical = []
                        for path, incoming in candidates.items():
                            if not path.startswith("APPS/") or path.count("/") < 2:
                                continue
                            try:
                                if read_fat32(snapshot, prefix//512, path) == incoming:
                                    identical.append("/" + path)
                            except AssertionError:
                                continue
                        assert identical and not paths.intersection(identical), "Update backed up an unchanged file"
            finally:
                guest.close()
            assert usb.read_bytes() == source

        def cold_boot(resolution, seed=False):
            variables = work / "vars.fd"
            shutil.copyfile(args.vars, variables)
            guest = Guest(str(args.qemu), None, work, disk=image, attach_disk=not fast_disk, boot_message=None, memory_mib=256,
                          extra_args=["-machine", "q35", *fast_disk, "-drive",
                                      f"if=pflash,format=raw,readonly=on,file={args.firmware.as_posix()}",
                                      "-drive", f"if=pflash,format=raw,file={variables.as_posix()}"])
            try:
                wait(work, "UEFI: persistent FAT32 system volume ready")
                wait(work, f"Display: active {resolution}, scale 100%")
                wait(work, "Desktop scheduler: ready")
                guest.key("ctrl-esc")
                guest.type("hardware\n")
                wait(work, "client=600x400")
                if seed:
                    guest.key("ctrl-alt-k")
                    guest.key("esc")
                    wait(work, "Boot: console ready")
                    guest.type("touch personal.txt\n")
                    guest.type("write personal.txt personal\n")
                    guest.type("mkdir /apps/extra\n")
                    guest.type("touch /apps/extra/user.dat\n")
                    guest.type("write /apps/extra/user.dat retained\n")
                    guest.type("shutdown\n")
                    wait(work, "Power: disks synchronized")
                    assert guest.process.wait(timeout=15) == 0
            finally:
                guest.close()

        setup(args.old_installer, "install")
        cold_boot("800x600", seed=True)
        old_trash = read_fat32(image.read_bytes(), prefix//512, "APPS/TRASH/TRASH.BIN")
        old = inspect_tree(image, 2048)[0]["EFI/BOOT/BOOTX64.EFI"] if not args.fresh else None
        if args.power_cut:
            setup(args.updater, "interrupt")
            setup(args.updater, "rollback")
            assert read_fat32(image.read_bytes(), prefix//512, "APPS/TRASH/TRASH.BIN") == old_trash
            cold_boot("800x600")
            print(f"PASS power cut during {args.power_cut}, rollback and cold boot", flush=True)
        setup(args.updater, "update")
        incoming = inspect_tree(args.updater, 2048)[0]["APPS/TRASH/TRASH.BIN"]
        assert incoming != old_trash
        assert read_fat32(image.read_bytes(), prefix//512, "APPS/TRASH/TRASH.BIN") == incoming
        if old:
            files = inspect_tree(image, 2048)[0]
            assert files["EFI/BOOT/XINYIOLD.EFI"] == old
            assert files["EFI/BOOT/BOOTX64.EFI"] != old
        cold_boot("1920x1080")
        setup(args.updater, "rollback")
        assert read_fat32(image.read_bytes(), prefix//512, "APPS/TRASH/TRASH.BIN") == old_trash
        if old:
            assert inspect_tree(image, 2048)[0]["EFI/BOOT/BOOTX64.EFI"] == old
        cold_boot("800x600")
        result = image.read_bytes()
        if original:
            assert result[:2048*512] == original[:2048*512]
            assert result[-33*512:] == original[-33*512:]
            assert b"FAT32 sample file" in result[prefix:]
    print("PASS in-place UEFI kernel and bundled app update and rollback, user files and separate apps preserved")


if __name__ == "__main__":
    main()
