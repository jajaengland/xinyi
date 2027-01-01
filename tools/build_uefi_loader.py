"""Build BOOTX64.EFI from a Live kernel and its 16 MiB FAT image."""
import argparse
from build_kernel import toolchain
import os
from pathlib import Path
import struct
import subprocess
import tempfile
import uuid

from install_qemu import verify_payload
from smoke import ROOT


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kernel", type=Path, required=True)
    parser.add_argument("--live-disk", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--data-partition", type=uuid.UUID, help="Build a persistent loader for this GPT partition UUID")
    parser.add_argument("--installer-template", action="store_true", help="Omit RAM data and leave the GPT UUID for setup")
    parser.add_argument("--connect-sata", action="store_true", help="Connect SATA drivers in firmware for a removable installer")
    parser.add_argument("--safe-video", action="store_true", help="Boot with an 800x600 framebuffer")
    args = parser.parse_args()
    if args.installer_template and args.data_partition:
        parser.error("Use either --installer-template or --data-partition")
    if args.data_partition is not None and args.data_partition.int == 0:
        parser.error("The data partition UUID must be nonzero")
    disk, size = verify_payload(args.live_disk, args.kernel)
    if len(disk) != 16 * 1024 * 1024:
        parser.error("Expected a 16 MiB Live disk")
    entry, _, memory = struct.unpack_from("<III", disk, 63 * 512 + 16)
    header = struct.pack("<II", entry, memory)
    loader = ROOT / "boot/uefi"
    args.output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=ROOT / "target") as tmp:
        kernel = Path(tmp) / "kernel.bin"
        transition = Path(tmp) / "transition.bin"
        kernel.write_bytes(header + disk[64 * 512:64 * 512 + size])
        subprocess.run(["nasm", "-f", "bin", str(loader / "transition.asm"), "-o", str(transition)], check=True)
        target = Path(tmp) / "target.bin"
        target.write_bytes(b"XINYI-GPT-TARGET" + (args.data_partition.bytes_le if args.data_partition else bytes([0xa5 if args.installer_template else 0])*16))
        ram_disk = args.live_disk.resolve()
        if args.data_partition or args.installer_template:
            ram_disk = Path(tmp) / "no-ram-disk"
            ram_disk.write_bytes(b"")
        env = dict(os.environ, XINYI_EFI_KERNEL=str(kernel), XINYI_EFI_DISK=str(ram_disk),
                   XINYI_EFI_TARGET=str(target),
                   XINYI_EFI_TRANSITION=str(transition))
        subprocess.run(["rustc", "+" + toolchain(), "--edition=2021", "--target", "x86_64-unknown-uefi", "-O",
                        "-C", "panic=abort", "-C", "link-arg=/debug:none", f"--remap-path-prefix={ROOT}=/xinyi",
                        *(["--cfg", "safe_video"] if args.safe_video else []),
                        *(["--cfg", "connect_sata"] if args.connect_sata else []),
                        str(loader / "main.rs"), "-o", str(args.output)], env=env, check=True)


if __name__ == "__main__":
    main()
