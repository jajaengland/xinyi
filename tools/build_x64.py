"""Build a standalone native x64 UEFI diagnostic disk without modifying i686 artifacts."""
import subprocess
from build_kernel import ROOT, toolchain
from build_uefi_usb import build

OUT = ROOT/'target/x64'
IMAGE = OUT/'xinyi-x64.img'


def build_x64():
    OUT.mkdir(parents=True, exist_ok=True)
    loader = OUT/'BOOTX64.EFI'
    subprocess.run(['rustc', '+'+toolchain(), '--edition=2021', '--target', 'x86_64-unknown-uefi',
                    '-O', '-C', 'panic=abort', '-C', 'no-redzone=yes', '-C', 'link-arg=/debug:none',
                    f'--remap-path-prefix={ROOT}=/xinyi',
                    str(ROOT/'boot/uefi/x64.rs'), '-o', str(loader)], check=True)
    IMAGE.write_bytes(build(loader.read_bytes()))
    print(IMAGE)


if __name__ == '__main__':
    build_x64()
