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
