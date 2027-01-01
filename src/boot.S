.section .text.boot, "ax"
.global _start
.type _start, %function

_start:
    // Preserve the boot protocol DTB pointer from x0 before using scratch registers.
    mov     x19, x0
    // Clear BSS before entering Rust.
    ldr     x0, =__bss_start
    ldr     x1, =__bss_end
1:
    cmp     x0, x1
    b.hs    2f
    str     xzr, [x0], #8
    b       1b
2:
    // QEMU ELF boot does not pass a DTB pointer in x0. CI loads the DTB
    // explicitly at this reserved address; real bootloaders keep their x0.
    cbnz    x19, 5f
    ldr     x19, =0x44000000
5:
    ldr     x2, =BOOT_DTB_PTR
    str     x19, [x2]
    ldr     x0, =__stack_top
    mov     sp, x0
    bl      install_exception_vectors
    // Permit compiler-generated FP/Advanced SIMD instructions at EL1.
    mrs     x0, CPACR_EL1
    mov     x1, #(3 << 20)
    orr     x0, x0, x1
    msr     CPACR_EL1, x0
    isb
    bl      rust_main

3:
    wfe
    b       3b
.size _start, . - _start

// Install the EL1 exception vector table.
.section .text, "ax"
.global install_exception_vectors
.type install_exception_vectors, %function
install_exception_vectors:
    adrp    x0, exception_vectors
    add     x0, x0, :lo12:exception_vectors
    msr     VBAR_EL1, x0
    isb
    ret
.size install_exception_vectors, . - install_exception_vectors

// AArch64 vector table: 16 entries, each 128 bytes, 2 KiB aligned.
// All exception classes enter a common fatal diagnostic path for now.
.balign 2048
.global exception_vectors
exception_vectors:
.balign 128
    b exception_vector_entry
.balign 128
    b exception_vector_entry
.balign 128
    b exception_vector_entry
.balign 128
    b exception_vector_entry
.balign 128
    b exception_vector_entry
.balign 128
    b el1_irq_entry
.balign 128
    b exception_vector_entry
.balign 128
    b exception_vector_entry
.balign 128
    b lower_el_sync_entry
.balign 128
    b lower_el_irq_entry
.balign 128
    b exception_vector_entry
.balign 128
    b exception_vector_entry
.balign 128
    b exception_vector_entry
.balign 128
    b exception_vector_entry
.balign 128
    b exception_vector_entry
.balign 128
    b exception_vector_entry

exception_vector_entry:
    mrs     x0, ESR_EL1
    mrs     x1, FAR_EL1
    mrs     x2, ELR_EL1
    bl      exception_rust_handler
4:
    wfe
    b       4b

// Save EL1 return context, drop into EL0 via eret, and resume here on SYS_EXIT or fault.
// Signature: extern "C" fn run_el0_sandbox(entry: u64, user_sp: u64) -> u64
.section .text, "ax"
.global run_el0_sandbox
.type run_el0_sandbox, %function
run_el0_sandbox:
    sub     sp, sp, #96
    stp     x19, x20, [sp, #0]
    stp     x21, x22, [sp, #16]
    stp     x23, x24, [sp, #32]
    stp     x25, x26, [sp, #48]
    stp     x27, x28, [sp, #64]
    stp     x29, x30, [sp, #80]

    adrp    x9, SANDBOX_RETURN_SP
    add     x9, x9, :lo12:SANDBOX_RETURN_SP
    mov     x10, sp
    str     x10, [x9]

    msr     ELR_EL1, x0
    msr     SP_EL0, x1
    mov     x11, #0x340
    msr     SPSR_EL1, x11
    isb
    eret
.size run_el0_sandbox, . - run_el0_sandbox

// Entry for synchronous exceptions from EL0 (offset 0x400: SVC, Data/Inst Abort, etc.)
.global lower_el_sync_entry
.type lower_el_sync_entry, %function
lower_el_sync_entry:
    sub     sp, sp, #288
    stp     x0,  x1,  [sp, #0]
    stp     x2,  x3,  [sp, #16]
    stp     x4,  x5,  [sp, #32]
    stp     x6,  x7,  [sp, #48]
    stp     x8,  x9,  [sp, #64]
    stp     x10, x11, [sp, #80]
    stp     x12, x13, [sp, #96]
    stp     x14, x15, [sp, #112]
    stp     x16, x17, [sp, #128]
    stp     x18, x19, [sp, #144]
    stp     x20, x21, [sp, #160]
    stp     x22, x23, [sp, #176]
    stp     x24, x25, [sp, #192]
    stp     x26, x27, [sp, #208]
    stp     x28, x29, [sp, #224]
    str     x30,      [sp, #240]

    mrs     x9,  ELR_EL1
    mrs     x10, SPSR_EL1
    mrs     x11, SP_EL0
    mrs     x12, ESR_EL1
    mrs     x13, FAR_EL1
    stp     x9,  x10, [sp, #248]
    stp     x11, x12, [sp, #264]
    str     x13,      [sp, #280]

    mov     x0, sp
    bl      lower_el_sync_handler
    cbnz    x0, sandbox_return_to_el1

    ldp     x9,  x10, [sp, #248]
    ldp     x11, x12, [sp, #264]
    msr     ELR_EL1,  x9
    msr     SPSR_EL1, x10
    msr     SP_EL0,   x11

    ldp     x0,  x1,  [sp, #0]
    ldp     x2,  x3,  [sp, #16]
    ldp     x4,  x5,  [sp, #32]
    ldp     x6,  x7,  [sp, #48]
    ldp     x8,  x9,  [sp, #64]
    ldp     x10, x11, [sp, #80]
    ldp     x12, x13, [sp, #96]
    ldp     x14, x15, [sp, #112]
    ldp     x16, x17, [sp, #128]
    ldp     x18, x19, [sp, #144]
    ldp     x20, x21, [sp, #160]
    ldp     x22, x23, [sp, #176]
    ldp     x24, x25, [sp, #192]
    ldp     x26, x27, [sp, #208]
    ldp     x28, x29, [sp, #224]
    ldr     x30,      [sp, #240]
    add     sp, sp, #288
    eret

sandbox_return_to_el1:
    adrp    x9, SANDBOX_RETURN_SP
    add     x9, x9, :lo12:SANDBOX_RETURN_SP
    ldr     x10, [x9]
    mov     sp, x10
    ldp     x19, x20, [sp, #0]
    ldp     x21, x22, [sp, #16]
    ldp     x23, x24, [sp, #32]
    ldp     x25, x26, [sp, #48]
    ldp     x27, x28, [sp, #64]
    ldp     x29, x30, [sp, #80]
    add     sp, sp, #96
    ret
.size lower_el_sync_entry, . - lower_el_sync_entry

.section .bss
.balign 8
SANDBOX_RETURN_SP:
    .quad 0

.section .text, "ax"
.global el1_irq_entry
.type el1_irq_entry, %function
el1_irq_entry:
    sub     sp, sp, #160
    stp     x0,  x1,  [sp, #0]
    stp     x2,  x3,  [sp, #16]
    stp     x4,  x5,  [sp, #32]
    stp     x6,  x7,  [sp, #48]
    stp     x8,  x9,  [sp, #64]
    stp     x10, x11, [sp, #80]
    stp     x12, x13, [sp, #96]
    stp     x14, x15, [sp, #112]
    stp     x16, x17, [sp, #128]
    stp     x18, x30, [sp, #144]
    bl      el1_irq_handler
    ldp     x0,  x1,  [sp, #0]
    ldp     x2,  x3,  [sp, #16]
    ldp     x4,  x5,  [sp, #32]
    ldp     x6,  x7,  [sp, #48]
    ldp     x8,  x9,  [sp, #64]
    ldp     x10, x11, [sp, #80]
    ldp     x12, x13, [sp, #96]
    ldp     x14, x15, [sp, #112]
    ldp     x16, x17, [sp, #128]
    ldp     x18, x30, [sp, #144]
    add     sp, sp, #160
    eret
.size el1_irq_entry, . - el1_irq_entry

.section .text, "ax"
.global lower_el_irq_entry
.type lower_el_irq_entry, %function
lower_el_irq_entry:
    sub     sp, sp, #160
    stp     x0,  x1,  [sp, #0]
    stp     x2,  x3,  [sp, #16]
    stp     x4,  x5,  [sp, #32]
    stp     x6,  x7,  [sp, #48]
    stp     x8,  x9,  [sp, #64]
    stp     x10, x11, [sp, #80]
    stp     x12, x13, [sp, #96]
    stp     x14, x15, [sp, #112]
    stp     x16, x17, [sp, #128]
    stp     x18, x30, [sp, #144]
    bl      lower_el_irq_handler
    cbnz    x0, sandbox_return_to_el1
    ldp     x0,  x1,  [sp, #0]
    ldp     x2,  x3,  [sp, #16]
    ldp     x4,  x5,  [sp, #32]
    ldp     x6,  x7,  [sp, #48]
    ldp     x8,  x9,  [sp, #64]
    ldp     x10, x11, [sp, #80]
    ldp     x12, x13, [sp, #96]
    ldp     x14, x15, [sp, #112]
    ldp     x16, x17, [sp, #128]
    ldp     x18, x30, [sp, #144]
    add     sp, sp, #160
    eret
.size lower_el_irq_entry, . - lower_el_irq_entry
