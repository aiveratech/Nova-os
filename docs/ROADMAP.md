# NOVA OS roadmap

## Milestone 01 — First boot
- Freestanding AArch64 Rust kernel
- QEMU `virt` entry point
- PL011 UART output
- CI build and serial-output smoke test

## Milestone 02 — CPU and exception foundations
- Identify current exception level and execution state
- Install an exception vector table
- Add structured panic and fault reporting
- Document the boot contract

## Milestone 03 — Memory foundations
- Parse the QEMU device tree
- Physical memory map and page allocator
- MMU page tables
- Heap allocator

## Milestone 04 — Device abstraction
- Device tree driver discovery
- Interrupt controller support
- Timer driver
- UART driver abstraction

## Milestone 05 — Mobile hardware research
- Select a supported development board first
- Study Android boot image and vendor boot requirements
- Device tree and bootloader integration
- Display, touch, storage, power and connectivity drivers

## Milestone 06 — System services and AI
- Capability-oriented service model
- Sandboxed application runtime
- Local inference service and model lifecycle
- Permission-gated assistant actions

## Not in the first prototype
- Flashing to a consumer phone
- Replacing Android on Redmi 14C
- Claiming Android app compatibility
- Running untrusted applications
