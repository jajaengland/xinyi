"""Check workspace focus and cross-desk moves on a private QEMU disk."""
import argparse
from pathlib import Path
import re
import shutil
import tempfile
import time
from smoke import Guest, ROOT

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--disk',type=Path,required=True)
    parser.add_argument('--qemu',default=shutil.which('qemu-system-i386') or r'C:\Program Files\qemu\qemu-system-i386.exe')
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(dir=ROOT/'target') as tmp:
        folder = Path(tmp)
        disk = folder/'system.img'
        shutil.copyfile(args.disk,disk)
        g = Guest(args.qemu, ROOT/'target/i686-unknown-none/release/rust-os', folder,
                  disk=disk, start_desktop=True, extra_args=['-vga','std'])
        def log():
            return (folder/'debug.log').read_text(errors='replace')
        def expect(start, pattern):
            deadline = time.monotonic()+10
            while time.monotonic()<deadline:
                match = re.search(pattern, log()[start:])
                if match:
                    return match
                time.sleep(.04)
            events = [line for line in log().splitlines() if not line.startswith('Syscall frame:')]
            raise AssertionError(pattern+'\n'+'\n'.join(events[-24:]))
        def switch(keys, desk, pid):
            start = len(log())
            g.key(keys)
            expect(start, f'Desktop: workspace {desk} focus={pid}\\b')
        pointer = [400,300]
        def move(x,y):
            while pointer != [x,y]:
                dx,dy = (max(-60,min(60,a-b)) for a,b in zip((x,y),pointer))
                g.call('input-send-event',{'events':[{'type':'rel','data':{'axis':axis,'value':value}}
                                                    for axis,value in [('x',dx),('y',dy)]]})
                pointer[0]+=dx
                pointer[1]+=dy
                time.sleep(.03)
        def click(x,y,button='left'):
            move(x,y)
            for down in (True,False):
                g.call('input-send-event',{'events':[{'type':'btn','data':{'button':button,'down':down}}]})
                time.sleep(.07)
        try:
            start = len(log())
            for down in (True,False):
                g.call('input-send-event',{'events':[{'type':'btn','data':{'button':'right','down':down}}]})
            g.key('down')
            g.key('ret')
            first = expect(start, r'Multiwindow: open pid=(\d+) ')[1]
            switch('ctrl-alt-right',2,0)
            start = len(log())
            g.key('ctrl-esc')
            g.type('counter\n')
            second = expect(start,r'Multiwindow: open pid=(\d+) ')[1]
            switch('ctrl-alt-left',1,first)
            switch('ctrl-alt-shift-right',2,first)
            start = len(log())
            g.key('alt-tab')
            expect(start,f'Multiwindow: keyboard focus pid={second}')
            switch('ctrl-alt-left',1,0)
            switch('ctrl-alt-right',2,second)
            time.sleep(.3)
            g.call('screendump',{'filename':str(ROOT/'target/workspaces.png'),'format':'png'})
            start = len(log())
            # Hover transfers focus without raising the partially covered terminal.
            click(10,170,'right')
            click(32,365)
            start = len(log())
            move(200,150)
            expect(start,f'Desktop: pointer focus pid={first}')
            start = len(log())
            move(460,300)
            expect(start,f'Desktop: pointer focus pid={second}')
            click(10,170,'right')
            click(32,365)
            start = len(log())
            move(200,150)
            move(460,300)
            assert 'Desktop: pointer focus' not in log()[start:]
            click(448,236)
            expect(start,f'Multiwindow: minimized pid={second}')
            g.key('meta_l-d')
            expect(start,'Desktop: hid 1 windows')
            click(490,560)
            expect(start,'Desktop: workspace 1 focus=0')
            click(540,560)
            expect(start,'Desktop: workspace 2 focus=0')
            g.key('meta_l-d')
            expect(start,'Desktop: restored 1 windows')
            switch('ctrl-alt-left',1,0)
            switch('ctrl-alt-right',2,first)
            click(12,172,'right')
            g.call('screendump',{'filename':str(ROOT/'target/workspace-menu.png'),'format':'png'})
            g.key('esc')
            start = len(log())
            click(120,114)
            expect(start,'maximized=true')
            click(64,15)
            expect(start,'maximized=false')
            click(72,114)
            expect(start,f'Multiwindow: close request pid={first}')
            expect(start,f'Scheduler: exit pid={first} code=0')
            pids=[second]
            for app in ['counter','counter'] + ['terminal']*5:
                start=len(log())
                if app=='terminal':
                    click(86,574)
                else:
                    g.key('ctrl-esc')
                    g.type('counter\n')
                pid=expect(start,r'Multiwindow: open pid=(\d+) ')[1]
                if app=='terminal':
                    expect(start,f'PTY: open .*owner={pid} ')
                pids.append(pid)
            assert len(set(pids))==8
            start=len(log())
            click(86,574)
            expect(start,'No room for another application')
            assert 'Multiwindow: open' not in log()[start:]
            # A text child still has a process slot when all eight windows are open.
            start=len(log())
            g.type('run hello\n')
            child=expect(start,r'Desktop: terminal launch pid=(\d+) name=')[1]
            expect(start,f'Scheduler: exit pid={child} code=0')
            editors=[]
            for i in range(4):
                click(140+92*i,585)
                start=len(log())
                g.type('run edit\n')
                editors.append(expect(start,r'Desktop: terminal launch pid=(\d+) name=edit')[1])
            assert len(set(editors))==4
            # Monitor needs an ordinary window. A failed launch must leave all editors intact.
            start=len(log())
            g.key('ctrl-shift-esc')
            expect(start,r'App load: failed name=/APPS/MONITOR/MONITOR.BIN reason=No room for another application')
            assert 'Scheduler: exit' not in log()[start:]
            for i,pid in enumerate(editors):
                click(140+92*i,585)
                start=len(log())
                g.key('ctrl-q')
                expect(start,f'Scheduler: exit pid={pid} code=0')
            start=len(log())
            click(230,559)
            expect(start,f'Multiwindow: restored pid={pids[1]} ')
            g.key('q')
            expect(start,f'Scheduler: exit pid={pids[1]} code=0')
            pids.pop(1)
            expect(start,'Taskbar: pids='+','.join(pids)+',0')
            start=len(log())
            click(325,585)
            expect(start,f'Multiwindow: restored pid={pids[-1]} ')
            for pid in reversed(pids):
                start=len(log())
                g.key('alt-f4')
                expect(start,f'Scheduler: exit pid={pid} code=0')
                if pid==pids[1]:
                    click(140,576)
            assert 'Xinyi panic:' not in log() and 'Scheduler: fault' not in log()
            print('PASS workspaces, pointer focus, eight windows, five PTYs, twelve processes, capacity and compaction')
        finally:
            g.close()

if __name__ == '__main__':
    main()
