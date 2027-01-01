"""Package BOOTX64.EFI in a compact MBR/FAT16 UEFI USB image."""
import argparse
from pathlib import Path
import struct

SECTOR = 512
START = 2048
RESERVED = 1
FAT_SECTORS = 128
ROOT_ENTRIES = 512
CLUSTER_SECTORS = 2
CLUSTER_BYTES = SECTOR * CLUSTER_SECTORS


def directory_entry(name, cluster, size=0, directory=False):
    entry = bytearray(32)
    entry[:11] = name
    entry[11] = 0x10 if directory else 0x20
    struct.pack_into("<H", entry, 24, 0x21)  # 1980-01-01
    struct.pack_into("<HI", entry, 26, cluster, size)
    return entry


def build(loader, *, empty=False, bios_image=None):
    sectors = 32 * 1024 * 1024 // SECTOR - START
    root_offset = RESERVED + 2 * FAT_SECTORS
    data_offset = root_offset + ROOT_ENTRIES * 32 // SECTOR
    clusters = (sectors - data_offset) // CLUSTER_SECTORS
    used = (len(loader) + CLUSTER_BYTES - 1) // CLUSTER_BYTES
    if (not loader and not empty) or used + 2 > clusters:
        raise ValueError("The EFI loader does not fit in the 32 MiB image")

    if bios_image is None:
        start = START
        image = bytearray((start + sectors) * SECTOR)
        entry = 446
    else:
        start = len(bios_image) // SECTOR
        first, count = struct.unpack_from("<II", bios_image, 454)
        if len(bios_image) != 16 * 1024 * 1024 or bios_image[510:512] != b"\x55\xaa" or any(bios_image[462:510]) or not 0 < first < first + count <= start:
            raise ValueError("Expected a 16 MiB BIOS image with one primary partition")
        image = bytearray(bios_image)
        image.extend(bytes(sectors * SECTOR))
        entry = 462
    image[entry + 4] = 0xef
    struct.pack_into("<II", image, entry + 8, start, sectors)
    image[510:512] = b"\x55\xaa"

    volume = memoryview(image)[start * SECTOR:]
    volume[:11] = b"\xeb\x3c\x90XINYI   "
    struct.pack_into("<HBHBHHBH", volume, 11, SECTOR, CLUSTER_SECTORS, RESERVED, 2,
                     ROOT_ENTRIES, sectors, 0xf8, FAT_SECTORS)
    struct.pack_into("<HHII", volume, 24, 63, 255, start, 0)
    struct.pack_into("<BBBI", volume, 36, 0x80, 0, 0x29, 0x58494e59)
    volume[43:62] = b"XINYI LIVE FAT16   "
    volume[510:512] = b"\x55\xaa"

    fat = bytearray(FAT_SECTORS * SECTOR)
    struct.pack_into("<4H", fat, 0, 0xfff8, 0xffff, 0xffff, 0xffff)
    for index in range(used):
        cluster = 4 + index
        struct.pack_into("<H", fat, cluster * 2, 0xffff if index + 1 == used else cluster + 1)
    for copy in range(2):
        offset = (RESERVED + copy * FAT_SECTORS) * SECTOR
        volume[offset:offset + len(fat)] = fat

    root = root_offset * SECTOR
    data = data_offset * SECTOR
    volume[root:root + 32] = directory_entry(b"EFI        ", 2, directory=True)
    for index, (cluster, parent, child) in enumerate([
        (2, 0, directory_entry(b"BOOT       ", 3, directory=True)),
        (3, 2, directory_entry(b"BOOTX64 EFI", 4, len(loader)) if loader else b""),
    ]):
        offset = data + index * CLUSTER_BYTES
        directory = (directory_entry(b".          ", cluster, directory=True)
                     + directory_entry(b"..         ", parent, directory=True) + child)
        volume[offset:offset + len(directory)] = directory
    offset = data + 2 * CLUSTER_BYTES
    volume[offset:offset + len(loader)] = loader
    return image


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("loader", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    try:
        image = build(args.loader.read_bytes())
    except ValueError as error:
        parser.error(str(error))
    args.output.parent.mkdir(parents=True, exist_ok=True)
    with args.output.open("xb") as output:
        output.write(image)


if __name__ == "__main__":
    main()
