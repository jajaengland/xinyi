"""Run the Legacy foundation checks without publishing or updating a release."""
import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from build_kernel import ROOT, build, toolchain
from install_qemu import verify_payload
from seed_apps import seed_apps
from smoke import Guest


def run(*args):
    print('+', *args, flush=True)
    subprocess.run([sys.executable, *args], cwd=ROOT, check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--integration', action='store_true',
                        help='Also build and exercise a private BIOS application disk')
    args = parser.parse_args()
    run('-m', 'unittest', 'discover', '-s', 'tools', '-p', 'test_smoke_harness.py')
    run('tools/test_host.py')
    if os.name == 'nt':
        for folder in (r'C:\msys64\usr\bin', r'C:\Program Files\qemu'):
            if Path(folder).is_dir():
                os.environ['PATH'] += os.pathsep + folder
    qemu = shutil.which('qemu-system-i386')
    if not qemu:
        parser.error('Install qemu-system-i386 or use tools/test_host.py for host-only checks.')
    os.environ['XINYI_RUST_TOOLCHAIN'] = toolchain()
    build()
    kernel = ROOT/'target/i686-unknown-none/release/rust-os'
    run('tools/desktop_boot_qemu.py', '--kernel', kernel)
    run('tools/smoke.py', '--kernel', kernel)
    if not args.integration:
        return
    with tempfile.TemporaryDirectory(prefix='foundation-', dir=ROOT/'target') as tmp:
        work = Path(tmp)
        disk = work/'system.img'
        with disk.open('xb') as stream:
            stream.truncate(16*1024*1024)
        guest = Guest(qemu, kernel, work, disk=disk)
        try:
            guest.command('install', 'To install, enter: install confirm')
            guest.type('install confirm\n')
            guest.wait_for('Installation complete:', timeout=30)
        finally:
            guest.close()
        run('tools/build_apps.py', '--output-dir', work)
        seed_apps(disk, work)
        verify_payload(disk, kernel)
        run('tools/monitor_qemu.py', '--disk', disk, '--qemu', qemu)
        run('tools/workspaces_qemu.py', '--disk', disk, '--qemu', qemu)
        run('tools/io_qemu.py', '--disk', disk, '--termination-only', '--native')
        run('tools/io_qemu.py', '--disk', disk, '--termination-only')
    print('Foundation integration passed', flush=True)


if __name__ == '__main__':
    main()
