# Nova-os

**Nova-os** is an experimental, freestanding **AArch64 Rust/Assembly kernel** for exploring memory management, EL0 sandboxing, and on-device inference.

The current target is QEMU `virt`. The project is not an Android replacement and has not been validated on physical devices.

> **Status:** Experimental prototype. The Milestone 10 watchdog demo is implemented and covered by the QEMU CI smoke test. Not production-ready; **do not flash** to consumer smartphones.

## Current Capabilities

- AArch64 kernel entry, early stack setup, PL011 UART, and EL1 exception diagnostics
- Bounds-checked, allocation-free FDT parsing, RAM discovery, and reserved-region tracking
- Physical frame allocation, page-backed heap, and a Rust global allocator
- 4 KiB MMU mappings, address-translation checks, and EL0-accessible sandbox pages
- Minimal EL0 syscalls and an isolated inference demo
- Fixed-capacity cooperative scheduler with capability-checked IPC and blocked receivers
- Physical timer interrupt test and watchdog preemption of an EL0 task
- GitHub Actions build, FDT host tests, and QEMU boot smoke test

## Architecture Overview

| Path | Responsibility |
| --- | --- |
| `src/boot.S` | AArch64 entry point, early stack setup, EL1 exception vectors, and EL0 transitions |
| `src/main.rs` | Kernel bootstrap and QEMU bring-up tests |
| `src/fdt.rs` | Bounds-checked, allocation-free FDT parser and memory discovery |
| `src/frame.rs`, `src/heap.rs`, `src/mmu.rs` | Physical frames, heap allocation, and page tables |
| `src/syscall.rs`, `src/scheduler.rs`, `src/ai_sandbox.rs`, `src/timer.rs` | EL0 syscalls, cooperative scheduling, inference demo, and timer/watchdog tests |
| `linker.ld` | Physical kernel memory layout and section symbols |
| `tests/` | Isolated host-side unit tests for FDT parsing |
| `.github/workflows/kernel.yml` | CI build, host tests, and QEMU boot smoke test |

## Build & Run (QEMU `virt`)

```bash
rustup target add aarch64-unknown-none
cargo build --release
qemu-system-aarch64 \
  -machine virt \
  -cpu cortex-a57 \
  -m 512M \
  -nographic \
  -kernel target/aarch64-unknown-none/release/nova-kernel
```

## EL0 Scheduler and IPC

Kernel-configured tasks use endpoint IDs and a per-task send mask; unauthorized or unknown endpoints are rejected. `SYS_YIELD` cooperatively switches tasks, `SYS_IPC_SEND` sends one `u64` to an endpoint, and `SYS_IPC_RECEIVE` consumes a queued message or blocks until one arrives. Mailboxes hold one message and return an error when full. The current scheduler is single-core and does not provide separate address spaces.

## Target Platforms & Roadmap

Primary targets are **QEMU `virt`** (CI/cloud ARM64 testing) and **open-documentation ARM64 SBCs** (e.g., Raspberry Pi class boards). Consumer phones with closed bootloaders/drivers (such as Redmi 14C) are explicitly out of scope for the current phase.

- [x] **Milestone 01–03:** Bare-metal AArch64 boot, PL011 UART, EL1 exception handling
- [x] **Milestone 04:** DTB/FDT validation and physical RAM range discovery
- [x] **Milestone 05:** Physical frame allocator (4 KiB pages) and reserved-region tracking
- [x] **Milestone 06:** MMU, page-backed heap, and EL0 sandbox foundations
- [x] **Milestone 07:** Fixed-capacity cooperative scheduler and capability-checked IPC
- [x] **Milestone 08:** Isolated AI inference demo
- [x] **Milestone 09:** Physical timer interrupt
- [x] **Milestone 10:** EL0 watchdog preemption demo

## Security & Current Limitations

The scheduler is cooperative, single-core, and limited to four kernel-configured tasks with one-message mailboxes. Tasks currently share EL0 page-table mappings; this is not a complete process model or production-grade security boundary. Filesystem, networking, and physical-device support are not implemented. Use it for research and emulation only.

## License

Licensed under **Apache-2.0**. See `LICENSE`.
