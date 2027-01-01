"""Build the i686 kernel and bundled apps with the same dated Rust toolchain."""
import os
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
PIN = 'nightly-2026-10-08'
COMMIT = '1d81eb4ad9cd207e3e638bd32b17ec4fce8412a6'


def toolchain():
    override = os.environ.get('XINYI_RUST_TOOLCHAIN')
    if override:
        return override
    # Accept an already installed undated alias only for the same compiler.
    installed = subprocess.check_output(['rustup', 'toolchain', 'list'], text=True)
    if any(line.startswith('nightly-') and line.split('-')[1] in ('x86_64','i686','aarch64')
           for line in installed.splitlines()):
        version = subprocess.check_output(['rustc', '+nightly', '-vV'], text=True)
        if 'commit-hash: ' + COMMIT in version.splitlines():
            return 'nightly'
    return PIN


def build():
    selected = toolchain()
    env = dict(os.environ, XINYI_RUST_TOOLCHAIN=selected, PYTHON=sys.executable)
    subprocess.run(['cargo', '+' + selected, 'build', '--locked', '--release',
                    '-Z', 'build-std=core'], cwd=ROOT, env=env, check=True)


if __name__ == '__main__':
    build()
