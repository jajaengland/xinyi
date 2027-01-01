"""Build freestanding Rust as a Xinyi flat BIN or static ELF32 executable."""
import argparse
from build_kernel import cargo_environment, toolchain as kernel_toolchain
import json
import os
from pathlib import Path
import struct
import subprocess
import tempfile
import sys

ROOT = Path(__file__).resolve().parents[1]
BASE = 0x40000000


def flat_image(elf):
    if elf[:7] != b"\x7fELF\x01\x01\x01" or struct.unpack_from("<H", elf, 18)[0] != 3:
        raise ValueError("Expected a little-endian i386 ELF image")
    if struct.unpack_from("<I", elf, 24)[0] != BASE:
        raise ValueError("Program entry must be 0x40000000")
    offset = struct.unpack_from("<I", elf, 28)[0]
    size, count = struct.unpack_from("<HH", elf, 42)
    image = bytearray()
    for index in range(count):
        kind, file_offset, address, _, file_size, memory_size, flags, _ = struct.unpack_from("<8I", elf, offset + index * size)
        if kind != 1 or memory_size == 0:
            continue
        if address < BASE or address + memory_size > BASE + 65536 or memory_size != file_size or flags & 2:
            raise ValueError("Program must be a read-only image within the 64 KiB user code area")
        end = address + file_size - BASE
        if end > len(image):
            image.extend(bytes(end - len(image)))
        image[address - BASE:end] = elf[file_offset:file_offset + file_size]
    if not image:
        raise ValueError("Program has no loadable bytes")
    return image


def executable_image(elf):
    # Keep only ELF/program headers and PT_LOAD contents; omit debug/symbol sections.
    count=struct.unpack_from('<H',elf,44)[0];ph=struct.unpack_from('<I',elf,28)[0];stride=struct.unpack_from('<H',elf,42)[0]
    loads=[list(struct.unpack_from('<8I',elf,ph+i*stride)) for i in range(count) if struct.unpack_from('<I',elf,ph+i*stride)[0]==1 and struct.unpack_from('<I',elf,ph+i*stride+20)[0]]
    header=bytearray(elf[:52]);struct.pack_into('<II',header,28,52,0);struct.pack_into('<HHHH',header,42,32,len(loads),0,0);struct.pack_into('<H',header,50,0)
    image=header+bytes(32*len(loads))
    for i,p in enumerate(loads):
        offset=len(image);offset+=((p[2]&4095)-offset)%4096
        image.extend(bytes(offset-len(image)));data=elf[p[1]:p[1]+p[4]];p[1]=offset;p[7]=4096
        struct.pack_into('<8I',image,52+i*32,*p);image.extend(data)
    if not loads or len(image)>1024*1024:raise ValueError('ELF executable file exceeds the 1 MiB loader limit')
    return image

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--force", action="store_true")
    parser.add_argument("--format", choices=("flat","elf"), default="flat")
    parser.add_argument("--link-object", type=Path, action="append", default=[],
                        help="Link a freestanding i386 object into an ELF program")
    args = parser.parse_args()
    if not args.source.is_file():
        parser.error("Source file does not exist")
    if args.output.exists() and not args.force:
        parser.error("Output exists; use --force to replace it")
    if args.link_object and args.format != "elf":
        parser.error("--link-object requires --format elf")
    if any(not path.is_file() for path in args.link_object):
        parser.error("Link object does not exist")
    objects = [flag for path in args.link_object
               for flag in ("-C", f"link-arg={path.resolve()}")]
    def run(*command):
        return subprocess.check_output(command, text=True)
    toolchain = "+" + kernel_toolchain()
    sysroot = Path(run("rustc", toolchain, "--print", "sysroot").strip())
    host = next(line.split(": ", 1)[1] for line in run("rustc", toolchain, "-vV").splitlines() if line.startswith("host: "))
    linker = sysroot / "lib/rustlib" / host / "bin" / ("rust-lld.exe" if host.endswith("windows-msvc") or host.endswith("windows-gnu") else "rust-lld")
    (ROOT / "target").mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="xinyi-program-", dir=ROOT / "target") as temporary:
        manifest = Path(temporary) / "Cargo.toml"
        manifest.write_text('[package]\nname="xinyi-user-program"\nversion="0.1.0"\nedition="2021"\n'
                            '[workspace]\n[[bin]]\nname="xinyi-user-program"\npath=' + json.dumps(args.source.resolve().as_posix()) +
                            '\n[profile.release]\npanic="abort"\nopt-level="s"\n', encoding="utf-8")
        built = subprocess.run(["cargo", toolchain, "rustc", "--manifest-path", str(manifest),
                        "--target", str(ROOT / "i686-unknown-none.json"), "--target-dir", str(ROOT / "target/user-build"),
                        "--release", "--offline", "-Z", "build-std=core,alloc" if args.format=="elf" else "build-std=core", "--message-format=json", "--",
                        "-C", "relocation-model=static",
                        "-C", f"linker={linker}", "-C", f"link-arg=-T{ROOT / ('sdk/user-elf.ld' if args.format=='elf' else 'sdk/user.ld')}",
                        "-C", "link-arg=--gc-sections", *(["--cfg","xinyi_elf"] if args.format=="elf" else []),
                        *objects], env=cargo_environment(sysroot), capture_output=True, text=True)
        sys.stderr.write(built.stderr)
        artifacts = []
        for line in built.stdout.splitlines():
            record = json.loads(line)
            if record.get("reason") == "compiler-message":
                sys.stderr.write(record["message"].get("rendered", ""))
            elif record.get("reason") == "compiler-artifact" and record.get("executable"):
                artifacts.append(Path(record["executable"]))
        built.check_returncode()
        elf_path = artifacts[-1]
        image = executable_image(elf_path.read_bytes()) if args.format=="elf" else flat_image(elf_path.read_bytes())
    args.output.parent.mkdir(parents=True, exist_ok=True)
    with args.output.open("wb" if args.force else "xb") as stream:
        stream.write(image)
    print(f"Built {args.output.resolve()}: {len(image)} bytes")


if __name__ == "__main__":
    main()
