BITS 64
; Microsoft x64 ABI: kernel entry in ECX, boot info in EDX.
; This copied page is identity mapped and resides below 4 GiB.
    cli
    lea rax, [rel gdt]
    mov [rel gdtr + 2], rax
    lgdt [rel gdtr]
    lea rax, [rel compat]
    push 8
    push rax
    retfq

BITS 32
compat:
    mov ax, 16
    mov ds, ax
    mov es, ax
    mov ss, ax
    mov fs, ax
    mov gs, ax
    mov eax, cr4
    btr eax, 17
    mov cr4, eax
    mov eax, cr0
    btr eax, 31
    mov cr0, eax
    mov eax, 0xc0000080
    xchg ecx, esi
    mov ecx, eax
    mov edi, edx
    rdmsr
    btr eax, 8
    wrmsr
    mov eax, cr4
    btr eax, 5
    mov cr4, eax
    mov ebx, edi
    mov eax, 0x2badb002
    jmp esi

align 8
gdt:
    dq 0, 0x00cf9a000000ffff, 0x00cf92000000ffff
gdtr:
    dw 23
    dq 0
