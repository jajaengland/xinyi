"""Boot the native x64 diagnostic image on QEMU with a private firmware store."""
import argparse
from pathlib import Path
import re
import shutil
import tempfile
import time
from build_x64 import IMAGE, OUT
from smoke import Guest


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--qemu', type=Path, default=shutil.which('qemu-system-x86_64') or
                        r'C:\Program Files\qemu\qemu-system-x86_64.exe')
    parser.add_argument('--firmware', type=Path)
    parser.add_argument('--vars', type=Path)
    parser.add_argument('--memory-mib', type=int, default=256)
    parser.add_argument('--high-memory', action='store_true')
    args = parser.parse_args()
    machine = 'q35,max-ram-below-4g=256M' if args.high_memory else 'q35'
    share = args.qemu.parent/'share'
    code = args.firmware or share/'edk2-x86_64-code.fd'
    with tempfile.TemporaryDirectory(dir=OUT) as tmp:
        work = Path(tmp)
        nvram = work/'vars.fd'
        shutil.copyfile(args.vars or share/'edk2-i386-vars.fd', nvram)
        guest = Guest(str(args.qemu), None, work, attach_disk=False, boot_message=None,
                      memory_mib=args.memory_mib, extra_args=['-machine',machine,
                      '-drive', f'if=pflash,format=raw,readonly=on,file={code.as_posix()}',
                      '-drive', f'if=pflash,format=raw,file={nvram.as_posix()}',
                      '-drive', f'format=raw,snapshot=on,file={IMAGE.as_posix()}'])
        log = work/'debug.log'
        def wait(message, count=1):
            end = time.monotonic()+18
            while log.read_text(errors='replace').count(message) < count:
                assert time.monotonic()<end, (message,log.read_text(errors='replace')[-600:])
                time.sleep(.05)
        try:
            wait('Xinyi x64: boot services exited')
            wait('GDT, IDT and breakpoint return ready')
            wait('stack guard fault on emergency stack verified')
            wait('frame reuse, heap and page permissions verified')
            wait('stack guard fault on emergency stack verified', 2)
            wait('guarded tasks, 128 yields and stack cleanup verified')
            wait('xinyi64> ')
            for command, expected in [('uname','Xinyi x86_64'),('memory','conventional pages'),
                                      ('paging','RX code, NX data'), ('heap','frames free'),
                                      ('display','GOP 1024x768'),('help','clear   halt')]:
                guest.type(command+'\n')
                wait(expected)
            # Exercise Shift, punctuation, release bytes, extended keys and editing.
            guest.type('Key1!')
            guest.key('left')
            guest.key('delete')
            guest.key('backspace')
            guest.type('board\n')
            wait('xinyi64> Keyboard')
            wait('dropped scancodes: 0')
            guest.key('up')
            guest.key('ret')
            wait('dropped scancodes: 0', 2)
            guest.key('up')
            guest.key('up')
            guest.key('up')
            guest.key('ret')
            wait('xinyi64> help', 2)
            for count in (1, 2):
                guest.type('uptime\n')
                wait('(100 Hz)', count)
            output = log.read_text(errors='replace')
            used = int(re.search(r'Heap (\d+) / 1048576 bytes used', output)[1])
            assert 0 < used < 1048576, used
            irq = re.search(r'IRQ1 events: (\d+), dropped scancodes: 0', output)
            assert irq and int(irq[1]) > 0, output[-500:]
            ticks = [int(t) for t in re.findall(r'PIT ticks: (\d+)', output)]
            assert 0 < ticks[0] < ticks[1], ticks
            pages = int(re.search(r'(\d+) conventional pages', output)[1])
            assert (args.memory_mib-100)*256 < pages <= args.memory_mib*256, pages
            root = int(re.search(r'kernel CR3=(0x[0-9a-f]+)', output)[1], 16)
            if args.high_memory:
                assert root >= 1 << 32, hex(root)
            print(f'{pages} pages, CR3={root:#x}, ticks={ticks}')
            time.sleep(.15)
            guest.call('screendump',{'filename':str(OUT/'console.png'),'format':'png'})
            for run in (1, 2):
                guest.type('demo\n')
                wait('Started two counters', run)
                guest.type('tasks\n')
                wait(f'2 active, {2*(run-1)} completed')
                guest.type('heap\n')
                wait('frames free', 2*run)
                guest.type('demo\n')
                wait('A demo is already running', run)
                wait('counter 0 finished', run)
                guest.type('tasks\n')
                wait(f'1 active, {2*run-1} completed')
                wait('counter 1 finished', run)
                guest.type('tasks\n')
                wait(f'0 active, {2*run} completed,')
                wait('counters 20/20 and 20/20', run)
                guest.type('heap\n')
                wait('frames free', 2*run+1)
            free = [int(n) for n in re.findall(r'(\d+) frames free', log.read_text(errors='replace'))]
            assert free == [free[0], free[0]-32, free[0], free[0]-32, free[0]], free
            print('PASS cooperative tasks, timed sleep, slot reuse and frame cleanup')
            guest.type('busy\n')
            wait('Started two CPU-bound workers')
            guest.type('tasks\n')
            wait('2 active, 4 completed')
            wait('Timer preemptions:', 7)
            guest.type('heap\n')
            wait('frames free', 6)
            guest.type('tasks\n')
            wait('Timer preemptions:', 8)
            busy = log.read_text(errors='replace').split('Started two CPU-bound workers')[-1]
            progress = re.findall(r'2 active, 4 completed, .*?counters (\d+)/20 and (\d+)/20', busy)
            assert len(progress)==2 and all(0<int(a)<int(b)<20 for a,b in zip(*progress)), busy
            preempts = list(map(int,re.findall(r'Timer preemptions: (\d+)',busy)))
            assert 0 < preempts[0] < preempts[1], busy
            # Poll guest progress instead of assuming host and PIT time match.
            for attempt in range(24):
                time.sleep(.25)
                guest.type('tasks\n')
                wait('Timer preemptions:', 9 + attempt)
                if '0 active, 6 completed' in log.read_text(errors='replace'):
                    break
            else:
                raise AssertionError('CPU-bound workers did not finish')
            guest.type('heap\n')
            wait('frames free', 7)
            after = log.read_text(errors='replace')
            stats = re.findall(r'Heap (\d+) / 1048576 bytes used, (\d+) frames free', after)
            assert stats[-1] == stats[-3], stats
            assert int(stats[-2][0]) == int(stats[-1][0]) + 8192, stats
            assert int(stats[-2][1]) == free[0]-32, stats
            print('PASS timer preemption, concurrent progress, console input and cleanup')
            guest.type('halt\n')
            wait('CPU halted.')
            print('PASS x64 native UEFI handoff, memory, display, keyboard and halt')
        finally:
            guest.close()
            shutil.copyfile(log,OUT/'boot.log')


if __name__=='__main__':
    main()
