"""Build and verify a BIOS-bootable release with its standard applications."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT=Path(__file__).resolve().parents[1]


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output-dir",type=Path,help="New directory; existing directories are refused")
    args=parser.parse_args()
    if args.output_dir and args.output_dir.exists():parser.error("Output directory already exists")
    environment=os.environ.copy()
    for directory in (r"C:\msys64\usr\bin",r"C:\Program Files\qemu"):
        if Path(directory).is_dir():environment["PATH"]=directory+os.pathsep+environment["PATH"]
    qemu=shutil.which("qemu-system-i386",path=environment["PATH"])
    if not qemu:parser.error("QEMU is required to verify the installed release")
    subprocess.run([sys.executable,str(ROOT/"tools/build_kernel.py")],cwd=ROOT,env=environment,check=True)
    if args.output_dir:
        directory=args.output_dir.resolve();directory.mkdir(parents=True)
    else:
        parent=ROOT/"target/releases";parent.mkdir(parents=True,exist_ok=True)
        directory=Path(tempfile.mkdtemp(prefix="xinyi-",dir=parent))
    kernel=ROOT/"target/i686-unknown-none/release/rust-os"
    image=directory/"xinyi.img"
    subprocess.run([sys.executable,str(ROOT/"tools/build_apps.py"),"--output-dir",str(directory)],cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/system_qemu.py"),"--package",str(directory),"--kernel",str(kernel),
                    "--qemu",qemu,"--output",str(image)],cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/desktop_boot_qemu.py"),"--disk",str(image),"--qemu",qemu],
                   cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/firmware_qemu.py"),"--package",str(directory),"--kernel",str(kernel)],
                   cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/mouse_qemu.py"),"--kernel",str(kernel),"--disk",str(image),"--vga","cirrus"],
                   cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/desktop_qemu.py"),"--kernel",str(kernel),"--disk",str(image),"--vga","cirrus"],
                   cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/window_qemu.py"),"--kernel",str(kernel),"--package",str(directory),"--disk",str(image),"--vga","cirrus","--usb"],
                   cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/window_drag_qemu.py"),"--disk",str(image),"--output",str(directory/"drag-check.json"),"--check"],
                   cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/launcher_qemu.py"),"--kernel",str(kernel),"--package",str(directory),"--disk",str(image),"--vga","cirrus","--usb"],
                   cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/multitask_qemu.py"),"--kernel",str(kernel),"--package",str(directory),"--disk",str(image),"--vga","cirrus","--usb"],
                   cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/desktop_apps_qemu.py"),"--disk",str(image),"--vga","cirrus","--usb"],
                   cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/window_drag_qemu.py"),"--disk",str(image),"--output",str(directory/"desktop-drag-check.json"),"--desktop","--check"],
                   cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/terminal_clipboard_qemu.py"),"--disk",str(image),"--vga","cirrus","--usb"],
                   cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/monitor_qemu.py"),"--disk",str(image),"--qemu",qemu],
                   cwd=ROOT,env=environment,check=True)
    for suite in ("pty_qemu.py", "files_qemu.py", "files_settings_qemu.py", "widgets_qemu.py", "elf_qemu.py", "large_files_qemu.py", "resize_qemu.py", "maximize_qemu.py", "window_lifecycle_qemu.py", "keyboard_qemu.py", "io_qemu.py"):
        subprocess.run([sys.executable,str(ROOT/"tools"/suite),"--disk",str(image),"--vga","cirrus","--usb"],
                       cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/audio_qemu.py"),"--disk",str(image)],cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/system_sounds_qemu.py"),"--disk",str(image)],cwd=ROOT,env=environment,check=True)
    for display in ("std","cirrus"):
        subprocess.run([sys.executable,str(ROOT/"tools/text_qemu.py"),"--disk",str(image),"--vga",display],cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/desktop_redesign_qemu.py"),"--disk",str(image),"--vga","cirrus","--usb"],cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/app_system_qemu.py"),"--disk",str(image),"--kernel",str(kernel)],cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/app_install_qemu.py"),"--disk",str(image),"--package",str(directory),"--kernel",str(kernel)],cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/app_manager_qemu.py"),"--disk",str(image),"--package",str(directory)],cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/app_updates_qemu.py"),"--disk",str(image),"--package",str(directory)],cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/desktop_recycle_qemu.py"),"--disk",str(image)],cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/trash_purge_qemu.py"),"--disk",str(image)],cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/trash_qemu.py"),"--disk",str(image)],cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/desktop_files_qemu.py"),"--disk",str(image)],cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/app_drop_qemu.py"),"--disk",str(image)],cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/drag_drop_qemu.py"),"--disk",str(image)],cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/network_qemu.py"),"--disk",str(image),"--kernel",str(kernel)],cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/async_load_qemu.py"),"--disk",str(image)],cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/large_apps_qemu.py"),"--disk",str(image)],cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/permissions_qemu.py"),"--disk",str(image)],cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/memory_boundaries_qemu.py"),"--disk",str(image)],cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/files_browser_qemu.py"),"--disk",str(image)],cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/settings_qemu.py"),"--disk",str(image)],cwd=ROOT,env=environment,check=True)
    for display in ("std","cirrus"):
        subprocess.run([sys.executable,str(ROOT/"tools/image_qemu.py"),"--disk",str(image),"--vga",display],cwd=ROOT,env=environment,check=True)
    for display in ("std","cirrus"):
        for mode in ("1024x768","1280x1024"):
            subprocess.run([sys.executable,str(ROOT/"tools/display_qemu.py"),"--disk",str(image),"--vga",display,"--mode",mode],cwd=ROOT,env=environment,check=True)
    for display in ("std","cirrus"):
        for scale in ("125","150"):
            subprocess.run([sys.executable,str(ROOT/"tools/scaling_qemu.py"),"--disk",str(image),"--vga",display,"--scale",scale],cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/stream_qemu.py"),"--disk",str(image)],cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/fsck_qemu.py"),"--disk",str(image)],cwd=ROOT,env=environment,check=True)
    subprocess.run([sys.executable,str(ROOT/"tools/power_qemu.py"),"--disk",str(image),"--kernel",str(kernel)],cwd=ROOT,env=environment,check=True)
    shutil.copyfile(kernel,directory/"rust-os")
    shutil.copyfile(ROOT/"programs/apps.txt",directory/"applications.txt")
    (directory/"README.txt").write_text(
        "Xinyi BIOS-bootable release\n\nPrograms are ordinary files in /APPS, not embedded in the kernel.\n"
        "ELF apps support writable globals, zeroed BSS and a private 1 MiB heap; run memdemo to try Vec/Box.\n"
        "The installed system drive mounts automatically. Type apps, run snake, run tetris, edit note.txt or notepad note.txt.\n"
        "Notepad Open/Save As browses folders; Terminal has a draggable scrollbar beside its full 80-column text area.\n"
        "Editor: Ctrl+S save, Ctrl+Shift+S Save As, Ctrl+O open, Ctrl+N new, Ctrl+Z/Y undo/redo, Ctrl+Q quit.\n"
        "Notepad: drag or Shift+arrows to select, Ctrl+A select all, Ctrl+C/X/V shared clipboard.\n"
        "Type terminal (or use Apps) for a graphical command window: help, pwd/cd, ls, cat, file operations and run APP.\n"
        "Terminal uses the normal shell; text programs run inside its window. Ctrl+C interrupts; Ctrl+Shift+C copies; Ctrl+V pastes.\n"
        "Each desktop app has its own working directory; terminal-launched children inherit that terminal's directory.\n"
        "Notepad supports 64 KiB ASCII documents, a scrollbar and four undo steps. EDIT/shell text commands and clipboard retain a 1024-byte limit. Save errors retain the document.\n"
        "Use disks to list numbered drives, use NUMBER to switch, and install NUMBER to preview installation.\n"
        "Installation copies /APPS from the currently mounted source to the destination after confirmation.\n"
        "BIOS disk/USB boots mount the actual boot filesystem as drive 0; IDE destinations use install NUMBER.\n"
        "PLAYER supports sampled audio: T tests sound, Ctrl+O opens PCM WAV up to 512 KiB, S stops, +/- changes volume.\n"
        "Player has read-and-audio access; the PCM stream is exclusive and released on exit/fault. Input voices are disabled.\n"
        "Settings includes voice sound volume, mute and Test voice. Save keeps the volume; Terminal also supports sounds test NAME.\n"
        "FONTS demonstrates proportional text, wrapping and clipping. +/- changes wrap width; Space toggles full width; Escape closes.\n"
        "Networking is OFF at boot; developer command: net experimental-enable. net off disables it.\n"
        "net shows DHCP IPv4, gateway, DNS and counters; ping 10.0.2.2 tests the QEMU router.\n"
        "Ping runs in the background; use ping to see its results. net dhcp requests a new lease.\n"
        "Initial networking uses RTL8139 Ethernet; Wi-Fi, DNS lookup, TCP and downloads are not implemented.\n"
        "QEMU speaker sound is enabled by Launch-Xinyi.cmd. Games: P pauses, R restarts, Escape quits.\n"
        "Graphics: QEMU std VGA, or BIOS VESA RGB565/24/32-bit on supported cards. Type bios for diagnostics. Use display 1280x1024 and uiscale 125, then restart the desktop for larger text and controls.\n"
        "Type mouse for the blue-screen PS/2 pointer/buttons/menu test; Escape exits.\n"
        "Startup opens the desktop automatically, with applications from /APPS and running-app buttons in the bottom taskbar.\n"
        "Choose Shell with no apps running, or press Escape on an empty desktop with no selection, for the console; type desktop to reopen.\n"
        "Apps opens text programs in Terminal automatically. The _ button minimizes; taskbar buttons restore.\n"
        "Windows can move partly off-screen; the bottom taskbar remains accessible.\n"
        "Type multitask for two concurrent protected counter windows; Q quits the focused app, C crashes it, Escape exits the demo.\n"
        "Ctrl+Alt+K stops the focused app; multitask hog verifies timer preemption of a CPU-bound app.\n"
        "Up to eight app windows run together. Open Monitor with Ctrl+Shift+Esc for CPU, RAM, drive usage and processes. Close apps before choosing Shell; Escape cancels menus or goes to the focused app.\n"
        "Choose FILES in Apps to browse folders, open files, create folders and confirm recycling.\n"
        "Drag lower-right grips to resize Files/Notepad; Terminal grows vertically and keeps 80 columns. Maximize/restore with the title-bar button or double-click; normal placement is remembered.\n"
        "shutdown flushes the disk and powers off or safely halts; in Desktop, save your work then shutdown confirm.\n"
        "Files: Ctrl/Shift-click selects multiple items; right-click opens actions. Copy/Move/Paste works across Files windows and transfers folders.\n"
        "Settings: choose desktop/title colours; Apply previews, Save writes /GUI.CFG for future boots.\n"
        "The mouse/windowtest tests and application windows use a simple built-in ASCII bitmap font.\n"
        "Notepad is /APPS/NOTEPAD/NOTEPAD.BIN: mouse toolbar, keyboard editing, Ctrl+S save, Ctrl+Q quit.\n"
        "This image boots with BIOS. Supported xHCI USB storage volumes mount read-only.\n"
        "run --read-only APP allows reads; run --isolated APP also blocks reads. Both block writes, shell controls, shared clipboard and child launches.\n"
        "Viewer defaults to read-only; ps displays access. Unflagged other apps remain trusted.\n"
        "BIGDEMO demonstrates a real >64 KiB ELF image, static asset, writable globals/BSS and heap; it defaults to isolated access.\n"
        "Desktop image reads yield; Ctrl+Alt+Esc cancels the active load. Closed launch terminals cancel pending children.\n"
        "Static ELF files may reach 1 MiB; flat images remain at 64 KiB. Installer copies larger apps.\n"
        "Viewer opens hex/ASCII pages of files up to 1 MiB; Ctrl+O opens, arrows/Page Up/Down/Home/End navigate.\n"
        "fsck audits the selected FAT16 volume from the physical console without writes.\n"
        "Unmount, then fsck repair-orphans previews cleanup; fsck confirm applies it. Live-chain damage requires manual recovery.\n"
        "Firmware writes are read back, but provide no portable cache-flush durability guarantee.\n"
        "Verified in QEMU: BIOS boot, actual app files, editor saves across cold boots and copying apps onto another drive.\n")
    # %~dp0 keeps the Windows launcher usable after moving the release folder.
    (directory/"Launch-Xinyi.cmd").write_text('@echo off\n"'+qemu+'" -m 128M -drive "file=%~dp0xinyi.img,format=raw,if=ide,index=0" -boot c -display sdl -name "Xinyi release" -audiodev dsound,id=speaker,in.voices=0,out.frequency=48000 -device AC97,audiodev=speaker -machine pcspk-audiodev=speaker -nic none\n')
    files=sorted(path for path in directory.rglob("*") if path.is_file())
    (directory/"SHA256SUMS.txt").write_text("".join(hashlib.sha256(path.read_bytes()).hexdigest()+"  "+path.relative_to(directory).as_posix()+"\n" for path in files))
    report={"directory":str(directory),"image":str(image),"kernel":str(directory/"rust-os"),"qemu":qemu}
    (ROOT/"target/latest-release.json").write_text(json.dumps(report,indent=2))
    print("Verified release: "+str(directory))


if __name__=="__main__":main()
