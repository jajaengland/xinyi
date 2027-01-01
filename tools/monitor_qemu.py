"""Exercise Monitor on a private copy of an installed desktop image."""
import argparse
from pathlib import Path
import re
import shutil
import tempfile
import time
from smoke import Guest, ROOT


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--disk', type=Path, required=True)
    parser.add_argument('--qemu', default=shutil.which('qemu-system-i386') or
                        r'C:\Program Files\qemu\qemu-system-i386.exe')
    parser.add_argument('--idle',action='store_true',help='Collect ten samples with no application running')
    parser.add_argument('--boot-disk', action='store_true', help='Boot the installed kernel through BIOS')
    args = parser.parse_args()
    output = ROOT/'target/monitor'
    if args.idle: output=output/'idle'
    output.mkdir(exist_ok=True,parents=True)
    with tempfile.TemporaryDirectory(dir=output) as tmp:
        work = Path(tmp)
        disk = work/'system.img'
        shutil.copyfile(args.disk, disk)
        g = Guest(args.qemu, None if args.boot_disk else ROOT/'target/i686-unknown-none/release/rust-os', work,
                  disk=disk, start_desktop=True, extra_args=['-vga', 'std'])
        def expect(message):
            deadline = time.monotonic()+10
            while message not in (work/'debug.log').read_text(errors='replace'):
                assert time.monotonic()<deadline, message
                time.sleep(.05)

        def capture(name):
            time.sleep(.3)
            g.call('screendump', {'filename': str(output/(name+'.png')), 'format':'png'})
        try:
            if args.idle:
                time.sleep(15)
            g.key('ctrl-esc')
            capture('apps')
            g.type('monitor\n')
            expect('client=736x480')
            expect('Monitor: A used=')
            time.sleep(1.25)
            capture('baseline')
            if args.idle:
                line=re.search(r'Monitor: idle samples=10 cpu_bp=(\d+) ram_kib=(\d+)',(work/'debug.log').read_text())
                assert line, 'Missing idle sample window'
                print(f'Idle desktop: {int(line[1])/100:.2f}% guest CPU, {line[2]} KiB used')
            g.key('ctrl-shift-esc')
            expect('Multiwindow: restored pid=')
            g.key('esc')
            expect('Scheduler: exit pid=')
            for app in ('counter','files','terminal','notepad'):
                g.key('ctrl-esc')
                g.type(app+'\n')
                time.sleep(.65)
            # Save into the disposable FAT16 fixture and check that the next
            # scan accounts for the newly allocated cluster.
            g.type('monitor write check')
            g.key('ctrl-s')
            g.type('mcheck.txt\n')
            time.sleep(.8)
            g.key('ctrl-shift-esc')
            deadline = time.monotonic()+10
            while (work/'debug.log').read_text(errors='replace').count('Monitor: A used=')<2:
                assert time.monotonic()<deadline, 'Monitor keyboard shortcut or volume scan failed'
                time.sleep(.05)
            time.sleep(1.6)
            capture('monitor')
            log = (work/'debug.log').read_text(errors='replace')
            scans = re.findall(r'Monitor: A used=(\d+) total=(\d+)', log)
            assert int(scans[-1][0]) > int(scans[0][0]) > 0, scans
            assert scans[-1][1] == scans[0][1], scans
            pids = re.findall(r'Multiwindow: open pid=(\d+) ',log)
            assert len(pids)==6, pids
            assert 'Scheduler: fault' not in log
            g.key('meta_l-up')
            expect('maximized=true')
            capture('maximized')
            g.key('meta_l-down')
            expect('maximized=false')
            g.key('spc')
            capture('paused')
            g.key('spc')
            g.key('down')
            g.key('delete')
            capture('confirm')
            g.key('esc')
            g.key('delete')
            g.key('y')
            expect('Scheduler: forced exit pid='+pids[2])
            g.key('esc')
            print('PASS Monitor, mounted volume, selection, cancel and process termination')
        finally:
            g.close()
            shutil.copyfile(work/'debug.log',output/'debug.log')


if __name__=='__main__':
    main()
