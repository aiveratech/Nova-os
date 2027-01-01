# NOVA OS roadmap

The checkboxes below describe implemented features, not production readiness. The current implementation and CI target QEMU `virt`.

## Implemented

- [x] **Milestones 01–03 — Boot, exceptions, and device tree:** AArch64 entry, EL1 exception diagnostics, and bounds-checked FDT discovery.
- [x] **Milestone 04 — Physical memory discovery:** RAM and reserved-region parsing.
- [x] **Milestone 05 — Frame allocator:** 4 KiB physical frames, reserved-region exclusion, and allocation/release checks.
- [x] **Milestone 06 — MMU and heap:** Page tables, dynamic mappings, page-backed heap, and Rust global allocator.
- [x] **Milestone 07 — Scheduler and IPC:** Fixed-capacity cooperative scheduling, capability-checked sends, and receiver block/wakeup. Tasks still share EL0 mappings.
- [x] **Milestone 08 — AI sandbox demo:** Minimal EL0 syscalls and an inference smoke test.
- [x] **Milestone 09 — Timer:** Physical timer interrupt test.
- [x] **Milestone 10 — Watchdog:** Timer-driven preemption test for an EL0 task.

## Planned

- Device abstraction and broader interrupt-controller support.
- A supported physical development board, followed by bootloader and device-tree integration.
- A general process/scheduling model and a more complete security design.
- Filesystem, networking, and broader model/runtime support.

## Out of scope for the current prototype

- Flashing to consumer phones or replacing Android.
- Claiming Android app compatibility.
- Running untrusted applications as a production-supported feature.
