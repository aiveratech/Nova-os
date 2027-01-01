# Nova-os

**Nova-os** is a memory-safe, freestanding **AArch64 Rust/Assembly microkernel** built for **isolated AI agents and deterministic on-device inference**.

Rather than competing with full smartphone ecosystems (Android/iOS), Nova-os focuses on a minimal, auditable kernel core that boots quickly on ARM64 hardware and virtualized environments—giving AI runtimes and autonomous agents hardware-enforced isolation without the bloat or memory-safety risks of legacy C kernels.

> **Status:** Early experimental kernel bootstrap (**Milestone 04 complete**). Run in QEMU only. Not production-ready and **do not flash** to consumer smartphones.

## Current Capabilities (Milestone 04 — Physical RAM Discovery)

- AArch64 Rust kernel entry point and early stack setup
- PL011 UART serial console output on QEMU `virt`
- 2 KiB-aligned EL1 exception vector table (`VBAR_EL1`)
- Critical exception diagnostics (`ESR_EL1`, `FAR_EL1`, `ELR_EL1`)
- Bootloader DTB pointer capture and allocation-free FDT validation
- Bounded FDT traversal and physical RAM range parsing
- Standard QEMU `-dtb` handoff in CI with GitHub Actions build and boot smoke tests

## Architecture Overview

| Path | Responsibility |
| --- | --- |
| `src/boot.S` | AArch64 entry point, early stack setup, and EL1 exception vectors |
| `src/main.rs` | Kernel bootstrap, PL011 UART output, exception diagnostics, and DTB reporting |
| `src/fdt.rs` | Bounds-checked, allocation-free FDT parser and RAM range discovery |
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

## Target Platforms & Roadmap

Primary targets are **QEMU `virt`** (CI/cloud ARM64 testing) and **open-documentation ARM64 SBCs** (e.g., Raspberry Pi class boards). Consumer phones with closed bootloaders/drivers (such as Redmi 14C) are explicitly out of scope for the current phase.

- [x] **Milestone 01–03:** Bare-metal AArch64 boot, PL011 UART, EL1 exception handling
- [x] **Milestone 04:** DTB/FDT validation and physical RAM range discovery
- [ ] **Milestone 05:** Physical frame allocator (4 KiB pages) and reserved-region tracking
- [ ] **Milestone 06:** MMU activation, page tables, and kernel/user isolation
- [ ] **Milestone 07:** Capability-based scheduler and minimal IPC
- [ ] **Milestone 08:** First isolated AI runtime / quantized inference demo inside a sandbox

## Security & Current Limitations

Nova-os does **not** yet provide process isolation, a filesystem, networking, or a production security model. It is intended for research, CI testing, and architecture bring-up in emulation.

## License

Licensed under **Apache-2.0**. *(Add a `LICENSE` file to the repository root before accepting external contributions.)*
