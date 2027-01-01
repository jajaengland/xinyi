"""Build the i686 kernel and bundled apps with the same dated Rust toolchain."""
import argparse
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


def source_flags(sysroot):
    # Keep useful panic locations without leaking the builder's home or checkout.
    return [f'--remap-path-prefix={ROOT}=/xinyi',
            f'--remap-path-prefix={sysroot}=/rust']


def cargo_environment(sysroot):
    env = os.environ.copy()
    # Cargo splits RUSTFLAGS on whitespace. Encoded flags preserve spaces in paths.
    encoded = env.get('CARGO_ENCODED_RUSTFLAGS')
    flags = encoded.split('\x1f') if encoded else env.get('RUSTFLAGS', '').split()
    for flag in source_flags(sysroot):
        if flag not in flags:
            flags.append(flag)
    env['CARGO_ENCODED_RUSTFLAGS'] = '\x1f'.join(flags)
    return env


def build(live=False):
    selected = toolchain()
    sysroot = subprocess.check_output(['rustc', '+' + selected, '--print', 'sysroot'], text=True).strip()
    env = dict(cargo_environment(sysroot), XINYI_RUST_TOOLCHAIN=selected, PYTHON=sys.executable)
    subprocess.run(['cargo', '+' + selected, 'build', '--locked', '--release',
                    *(['--features', 'live'] if live else []),
                    '-Z', 'build-std=core'], cwd=ROOT, env=env, check=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--live', action='store_true', help='Build the RAM-backed Live kernel')
    build(live=parser.parse_args().live)
