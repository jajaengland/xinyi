"""Exercise polled xHCI enumeration before and after USB attachment in QEMU."""
import argparse
from pathlib import Path
import re
import shutil
import tempfile
import time

from smoke import Guest, ROOT
from install_qemu import fnv


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kernel", type=Path, required=True)
    args = parser.parse_args()
    qemu = shutil.which("qemu-system-i386") or r"C:\Program Files\qemu\qemu-system-i386.exe"
    with tempfile.TemporaryDirectory(dir=ROOT/"target") as tmp:
        work = Path(tmp)
        image = work/"usb.img"
        original = b"USB probe sentinel" + bytes(2*1024*1024-18)
        image.write_bytes(original)
        guest = Guest(qemu, args.kernel.resolve(), work, attach_disk=False, extra_args=[
            "-machine", "q35", "-device", "qemu-xhci,id=xhci", "-device", "usb-mouse,bus=xhci.0,port=1,id=mouse",
            "-blockdev", f"driver=file,node-name=usbfile,filename={image.as_posix()}",
            "-blockdev", "driver=raw,file=usbfile,node-name=usbdrive",
            "-device", "usb-storage,bus=xhci.0,port=2,drive=usbdrive,id=stick",
        ])
        try:
            def probe(storage):
                guest.command("usb probe", "USB probe complete.")
                screen = guest.screen()
                assert "xHCI" in screen
                expected = f"USB storage: 4096 sectors, LBA 0 read checksum {fnv(original[:512]):08x}"
                assert (expected in screen) == storage, screen
                return re.findall(r"USB port (\d+): [0-9a-f]{4}:[0-9a-f]{4} device class", screen)
            initial = probe(True)
            assert len(initial) == 2, guest.screen()
            guest.call("device_del", {"id": "stick"})
            time.sleep(.5)
            assert len(probe(False)) == 1, guest.screen()
            guest.call("device_add", {"driver": "usb-storage", "bus": "xhci.0",
                                      "port": "2", "drive": "usbdrive", "id": "stick"})
            time.sleep(.5)
            assert probe(True) == initial, guest.screen()
            guest.call("device_del", {"id": "stick"})
            guest.call("device_del", {"id": "mouse"})
            time.sleep(.5)
            assert not probe(False), guest.screen()
            empty_screen = guest.screen()
            for message in ("0/0/0/0", "Before handoff PORTSC:", "After settling PORTSC:", "0 connected of"):
                assert message in empty_screen, empty_screen
        finally:
            guest.close()
        assert image.read_bytes() == original
    print("PASS xHCI enumeration, storage reads, unplug/replug, empty-port diagnostics and unchanged disk")


if __name__ == "__main__":
    main()
