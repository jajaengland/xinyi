"""Cross-check Xinyi media and stage only the three images and checksums."""
import argparse
import hashlib
from pathlib import Path
import tempfile
import tomllib

from folders_qemu import inspect_tree

ROOT = Path(__file__).resolve().parents[1]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("bios", "usb", "preview", "output"):
        parser.add_argument("--" + name, type=Path, required=True)
    args = parser.parse_args()
    if not __debug__:
        parser.error("FAT validation requires Python assertions")
    if args.output.exists():
        parser.error("Choose a new output directory")
    version = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]["version"]
    args.output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=args.output.parent) as work:
        stage = Path(work) / "images"
        stage.mkdir()
        hashes = []

        def copy(source, label):
            dest = stage / f"xinyi-{version}-{label}.img"
            data = source.read_bytes()
            if data[510:512] != b"\x55\xaa":
                parser.error(f"Missing boot signature in {source}")
            normalized = data.lower().replace(b"\\", b"/")
            for folder in (ROOT, Path.home()):
                prefix = folder.as_posix().encode().lower().rstrip(b"/")
                if prefix and prefix + b"/" in normalized:
                    parser.error(f"Local build path in {source}. Rebuild with path remapping.")
            dest.write_bytes(data)
            hashes.append(f"{hashlib.sha256(data).hexdigest()}  {dest.name}\n")
            return dest

        bios = copy(args.bios, "bios")
        usb = copy(args.usb, "usb")
        preview = copy(args.preview, "x64-preview")
        apps = inspect_tree(bios, 2048)[0]
        live = inspect_tree(usb, 2048)[0]
        if not apps.get("APPS/MONITOR/MONITOR.BIN") or any(not p.startswith("APPS/") for p in apps):
            parser.error("Expected a clean desktop image with Monitor")
        if live.pop("SETUP.CFG", None) != b"menu" or live.pop("LIVE.CFG", None) != b"live":
            parser.error("USB must offer both Live and Installer")
        if not live.pop("UEFI.EFI", b"").startswith(b"MZ") or live != apps:
            parser.error("Missing installer template or mismatched application bundles")
        path = "EFI/BOOT/BOOTX64.EFI"
        loader = inspect_tree(usb, 32768)[0][path]
        native = inspect_tree(preview, 2048)[0][path]
        volume = usb.read_bytes()[2048*512:32768*512]
        if volume not in loader or volume in native or not native.startswith(b"MZ"):
            parser.error("Expected matching UEFI live volume and separate native preview")
        (stage / "SHA256SUMS.txt").write_bytes("".join(hashes).encode("ascii"))
        stage.rename(args.output)
        print(f"Verified {len(apps)} bundled files and staged images in {args.output}")


if __name__ == "__main__":
    main()
