"""Build the optional 7-Zip Terminal app as a Xinyi .XAP package."""

import argparse
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from package_app import build

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "programs/sevenzip"
SDK = SOURCE / "vendor/lzma"
DECODER_SOURCES = (
    "7zArcIn.c", "7zBuf.c", "7zBuf2.c", "7zCrc.c", "7zDec.c", "7zStream.c",
    "Bcj2.c", "Bra.c", "Bra86.c", "BraIA64.c", "Delta.c", "Lzma2Dec.c",
    "LzmaDec.c", "Ppmd7.c", "Ppmd7Dec.c",
)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--clang", default="clang", help="Path to a Clang executable")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--force", action="store_true")
    args = parser.parse_args()
    if args.output.exists() and not args.force:
        parser.error("Output exists; use --force to replace it")

    (ROOT / "target").mkdir(exist_ok=True)
    flags = [
        "--target=i686-unknown-none", "-march=i686", "-mno-mmx", "-mno-sse",
        "-std=c11", "-Os", "-ffreestanding", "-fno-pic", "-fno-stack-protector",
        "-ffunction-sections", "-fdata-sections", "-fno-strict-aliasing",
        "-DZ7_EXTRACT_ONLY", "-DZ7_PPMD_SUPPORT", "-DZ7_CRC_NUM_TABLES=1",
        "-I", str(SOURCE / "freestanding"), "-I", str(SDK),
    ]
    with tempfile.TemporaryDirectory(prefix="xinyi-sevenzip-", dir=ROOT / "target") as temporary:
        work = Path(temporary)
        link_args = []
        for source in (SOURCE / "archive.c", *(SDK / name for name in DECODER_SOURCES)):
            object_file = work / source.with_suffix(".o").name
            subprocess.run([args.clang, *flags, "-c", str(source), "-o", str(object_file)],
                           check=True)
            link_args.extend(("--link-object", str(object_file)))

        bundle = work / "SEVENZIP"
        bundle.mkdir()
        subprocess.run([
            sys.executable, str(ROOT / "tools/build_program.py"), str(SOURCE / "main.rs"),
            "--format", "elf", "--output", str(bundle / "SEVENZIP.ELF"), *link_args,
        ], check=True)
        shutil.copyfile(SOURCE / "sevenzip.app", bundle / "SEVENZIP.APP")
        shutil.copyfile(SDK / "LICENSE.TXT", bundle / "LICENSE.TXT")
        payload = build(bundle)

    args.output.parent.mkdir(parents=True, exist_ok=True)
    with args.output.open("wb" if args.force else "xb") as output:
        output.write(payload)
    print(f"Built {args.output.resolve()}: {len(payload)} bytes")


if __name__ == "__main__":
    main()
