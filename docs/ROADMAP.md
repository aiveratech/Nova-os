# NOVA OS roadmap

## Milestone 01 — First boot
- Freestanding AArch64 Rust kernel
- QEMU `virt` entry point
- PL011 UART output
- CI build and serial-output smoke test

## Milestone 02 — CPU and exception foundations
- Identify current exception level and execution state
- Install a 2 KiB-aligned EL1 exception vector table
- Route exception classes to a fatal diagnostic handler
- Report ESR_EL1, FAR_EL1 and ELR_EL1 over serial
- Validate the vector table and boot path in QEMU

## Milestone 03 — Device tree discovery
- Preserve the bootloader-provided DTB pointer from x0
- Validate FDT header and structure bounds without heap allocation
- Enumerate memory node names on QEMU virt
- Parse memory reg using inherited address/size cell counts
- Report and test QEMU RAM base and size

## Milestone 05 — Memory foundations
- Parse the QEMU device tree
- Physical memory map and page allocator
- MMU page tables
- Heap allocator

## Milestone 05 — Device abstraction
- Device tree driver discovery
- Interrupt controller support
- Timer driver
- UART driver abstraction

## Milestone 06 — Mobile hardware research
- Select a supported development board first
- Study Android boot image and vendor boot requirements
- Device tree and bootloader integration
- Display, touch, storage, power and connectivity drivers

## Milestone 07 — System services and AI
- Capability-oriented service model
- Sandboxed application runtime
- Local inference service and model lifecycle
- Permission-gated assistant actions

## Not in the first prototype
- Flashing to a consumer phone
- Replacing Android on Redmi 14C
- Claiming Android app compatibility
- Running untrusted applications
