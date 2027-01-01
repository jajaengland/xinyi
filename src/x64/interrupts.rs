use crate::debug;
use core::{
    arch::{asm, global_asm},
    sync::atomic::{AtomicU64, Ordering},
};

#[repr(C, packed)]
struct Descriptor {
    limit: u16,
    base: u64,
}
static mut GDT: [u64; 5] = [0, 0x00af9b000000ffff, 0x00cf93000000ffff, 0, 0];
static mut TSS: [u8; 104] = [0; 104];
const STACK: usize = 16 * 1024;
static mut FAULT_STACKS: [u8; STACK * 2] = [0; STACK * 2];
static PROBE_SP: AtomicU64 = AtomicU64::new(0);

static mut IDT: [[u64; 2]; 256] = [[0; 2]; 256];
static TICKS: AtomicU64 = AtomicU64::new(0);
static BREAKS: AtomicU64 = AtomicU64::new(0);

global_asm!(r#"
.text
xinyi_keyboard:
    // Preserve all SysV volatile registers and the interrupted FP/SIMD state.
    push rax
    push rcx
    push rdx
    push rsi
    push rdi
    push r8
    push r9
    push r10
    push r11
    push rbx
    mov rbx, rsp
    and rsp, -16
    sub rsp, 512
    fxsave64 [rsp]
    cld
    call {keyboard}
    mov al, 0x20
    out 0x20, al
    fxrstor64 [rsp]
    mov rsp, rbx
    pop rbx
    pop r11
    pop r10
    pop r9
    pop r8
    pop rdi
    pop rsi
    pop rdx
    pop rcx
    pop rax
    iretq
xinyi_tick:
    push rax
    lock inc qword ptr [rip + {ticks}]
    mov al, 0x20
    out 0x20, al
    // IRQ0 is acknowledged before leaving the task. A zero dispatcher
    // pointer means the CPU was already running the scheduler or console.
    cmp qword ptr [rip + {dispatcher}], 0
    je tick_done
    push rcx
    push rdx
    push rsi
    push rdi
    push r8
    push r9
    push r10
    push r11
    cld
    // The long-mode IRQ frame and nine pushes leave RSP 16-byte aligned.
    xor edi, edi
    mov rsi, {preempt}
    call {switch}
    pop r11
    pop r10
    pop r9
    pop r8
    pop rdi
    pop rsi
    pop rdx
    pop rcx
tick_done:
    pop rax
    iretq
xinyi_break:
    lock inc qword ptr [rip + {breaks}]
    iretq
xinyi_unexpected:
    mov edi, 255
    jmp fatal_common
xinyi_invalid:
    mov edi, 6
    jmp fatal_common
xinyi_double:
    mov edi, 8
    jmp fatal_common
xinyi_gp:
    mov edi, 13
    jmp fatal_common
// Temporary page fault handler, installed only for the guard probe. Check
// the exact faulting instruction, address and supervisor read error code.
xinyi_probe:
    mov rax, [rdi]
probe_done:
    ret
xinyi_probe_fault:
    cmp qword ptr [rsp], 0
    jne xinyi_page
    mov rax, cr2
    cmp rax, rdi
    jne xinyi_page
    lea rax, [rip + xinyi_probe]
    cmp [rsp + 8], rax
    jne xinyi_page
    mov [rip + {probe_sp}], rsp
    lea rax, [rip + probe_done]
    mov [rsp + 8], rax
    add rsp, 8
    iretq
xinyi_page:
    mov edi, 14
fatal_common:
    cli
    cld
    mov rsi, cr2
    and rsp, -16
    call {fatal}
    ud2
"#, dispatcher=sym super::tasks::DISPATCH_SP, switch=sym super::tasks::xinyi_switch, preempt=const super::tasks::PREEMPT, probe_sp=sym PROBE_SP, keyboard=sym keyboard_irq, ticks=sym TICKS, breaks=sym BREAKS, fatal=sym fatal);

extern "C" {
    fn xinyi_keyboard();
    fn xinyi_tick();
    fn xinyi_break();
    fn xinyi_unexpected();
    fn xinyi_invalid();
    fn xinyi_double();
    fn xinyi_gp();
    fn xinyi_page();
    fn xinyi_probe_fault();
}

extern "sysv64" fn fatal(vector: u32, cr2: u64) -> ! {
    debug::write_fmt(format_args!(
        "Xinyi x64: fatal vector {} CR2={:#x}\n",
        vector, cr2
    ));
    loop {
        unsafe { asm!("hlt") }
    }
}
fn gate(handler: unsafe extern "C" fn()) -> [u64; 2] {
    let p = handler as usize as u64;
    [
        (p & 65535) | (8 << 16) | (0x8e << 40) | ((p & 0xffff0000) << 32),
        p >> 32,
    ]
}

fn ist(handler: unsafe extern "C" fn(), index: u64) -> [u64; 2] {
    let mut entry = gate(handler);
    entry[0] |= index << 32;
    entry
}

// Called on the boot CPU with external interrupts disabled.
pub unsafe fn test_guard(guard: u64) {
    extern "sysv64" {
        fn xinyi_probe(address: u64);
    }
    let page = core::ptr::addr_of_mut!(IDT).cast::<[u64; 2]>().add(14);
    PROBE_SP.store(0, Ordering::Relaxed);
    page.write_volatile(ist(xinyi_probe_fault, 1));
    xinyi_probe(guard);
    page.write_volatile(ist(xinyi_page, 1));
    let bottom = core::ptr::addr_of!(FAULT_STACKS) as u64;
    assert!((bottom..bottom + STACK as u64).contains(&PROBE_SP.load(Ordering::Relaxed)));
    debug::write_str("Xinyi x64: stack guard fault on emergency stack verified\n");
}

pub unsafe fn install() {
    // Long-mode TSS: IST1 for page faults and a separate IST2 for double faults.
    let tss = core::ptr::addr_of_mut!(TSS).cast::<u8>();
    let stacks = core::ptr::addr_of!(FAULT_STACKS) as usize;
    tss.add(36).cast::<usize>().write_unaligned(stacks + STACK);
    tss.add(44)
        .cast::<usize>()
        .write_unaligned(stacks + 2 * STACK);
    tss.add(102).cast::<u16>().write_unaligned(104);
    let base = tss as u64;
    GDT[3] = 103 | ((base & 0xffffff) << 16) | (0x89 << 40) | (((base >> 24) & 255) << 56);
    GDT[4] = base >> 32;
    let gdtr = Descriptor {
        limit: 39,
        base: core::ptr::addr_of!(GDT) as u64,
    };
    let idt = core::ptr::addr_of_mut!(IDT).cast::<[u64; 2]>();
    for i in 0..256 {
        idt.add(i).write(gate(xinyi_unexpected));
    }
    for (i, handler) in [
        (3, xinyi_break as unsafe extern "C" fn()),
        (6, xinyi_invalid),
        (13, xinyi_gp),
        (32, xinyi_tick),
        (33, xinyi_keyboard),
    ] {
        idt.add(i).write(gate(handler));
    }
    idt.add(8).write(ist(xinyi_double, 2));
    idt.add(14).write(ist(xinyi_page, 1));
    let idtr = Descriptor {
        limit: 4095,
        base: idt as u64,
    };
    asm!("lgdt [{g}]","push 8","lea rax, [rip + 2f]","push rax","retfq","2:",
        "mov ax, 16","mov ds, ax","mov es, ax","mov ss, ax","mov ax,24","ltr ax","lidt [{i}]",
        g=in(reg)&gdtr,i=in(reg)&idtr,out("rax") _);
    asm!("int3");
    assert_eq!(BREAKS.load(Ordering::Relaxed), 1);
    debug::write_str("Xinyi x64: GDT, IDT and breakpoint return ready\n");
}

pub unsafe fn start_irqs() -> bool {
    let keyboard = enable_keyboard();
    // QEMU PC legacy PIC, IRQ0 and IRQ1 enabled. PIT channel 0 at ~100 Hz.
    let div = 1193182u32 / 100;
    for (port, value) in [
        (0x20u16, 0x11u8),
        (0xa0, 0x11),
        (0x21, 32),
        (0xa1, 40),
        (0x21, 4),
        (0xa1, 2),
        (0x21, 1),
        (0xa1, 1),
        (0x21, if keyboard { 0xfc } else { 0xfe }),
        (0xa1, 0xff),
        (0x43, 0x36),
        (0x40, div as u8),
        (0x40, (div >> 8) as u8),
    ] {
        asm!("out dx, al",in("dx")port,in("al")value,options(nostack));
    }
    asm!("sti");
    keyboard
}
pub fn ticks() -> u64 {
    TICKS.load(Ordering::Relaxed)
}
static KEY_IRQS: AtomicU64 = AtomicU64::new(0);
pub fn key_irqs() -> u64 {
    KEY_IRQS.load(Ordering::Relaxed)
}

unsafe fn read(port: u16) -> u8 {
    let value;
    asm!("in al, dx",in("dx") port,out("al") value,options(nostack));
    value
}
unsafe fn send(port: u16, byte: u8) -> bool {
    for _ in 0..100_000 {
        if read(0x64) & 2 == 0 {
            asm!("out dx, al",in("dx")port,in("al")byte,options(nostack));
            return true;
        }
    }
    false
}
// QEMU firmware leaves the keyboard scanning. Pause the first port while
// enabling IRQ1 and set 1 translation, preserving the second port config.
unsafe fn enable_keyboard() -> bool {
    if !send(0x64, 0xad) {
        return false;
    }
    for _ in 0..32 {
        if read(0x64) & 1 == 0 {
            break;
        }
        read(0x60);
    }
    if !send(0x64, 0x20) {
        return false;
    }
    for _ in 0..100_000 {
        let status = read(0x64);
        if status & 1 != 0 {
            let config = read(0x60);
            if status & 0xe0 != 0 {
                continue;
            }
            return send(0x64, 0x60) && send(0x60, config | 0x41) && send(0x64, 0xae);
        }
    }
    false
}

unsafe extern "sysv64" fn keyboard_irq() {
    KEY_IRQS.fetch_add(1, Ordering::Relaxed);
    for _ in 0..32 {
        let status = read(0x64);
        if status & 1 == 0 {
            break;
        }
        let byte = read(0x60);
        if status & 0x20 != 0 {
            continue;
        }
        if status & 0xc0 != 0 {
            crate::keyboard::bad_byte();
        } else {
            crate::keyboard::push_scancode(byte);
        }
    }
}

pub fn key(mut dispatch: impl FnMut() -> bool) -> crate::keyboard::Key {
    loop {
        let ready = dispatch();
        // Check with interrupts masked so IRQ1 cannot race the sleep.
        unsafe { asm!("cli", options(nostack)) }
        if crate::keyboard::queued_scancodes() == 0 {
            if ready {
                unsafe { asm!("sti", options(nostack)) }
            } else {
                unsafe { asm!("sti", "hlt", options(nostack)) }
            }
        } else {
            unsafe { asm!("sti", options(nostack)) }
            if let Some(k) = crate::keyboard::poll_key() {
                return k;
            }
        }
    }
}
