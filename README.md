# Nova-os

**Nova-os** is a memory-safe, freestanding **AArch64 Rust/Assembly microkernel** built for **isolated AI agents and deterministic on-device inference**.

Rather than competing with full smartphone ecosystems (Android/iOS), Nova-os focuses on a minimal, auditable kernel core that boots quickly on ARM64 hardware and virtualized environments—giving AI runtimes and autonomous agents hardware-enforced isolation without the bloat or memory-safety risks of legacy C kernels.

> **Status:** Experimental kernel (**Milestone 13 complete**). Run in QEMU only. Not production-ready and **do not flash** to consumer smartphones.
>
> **Live demo:** **[Run Nova-os in the browser](https://novaos-do70.onrender.com/)**

## Current Capabilities (Milestone 13 — ASID Scheduling & NMOD Inference)

- AArch64 Rust kernel entry point and early stack setup
- PL011 UART serial console output on QEMU `virt`
- 2 KiB-aligned EL1 exception vector table (`VBAR_EL1`)
- Critical exception diagnostics (`ESR_EL1`, `FAR_EL1`, `ELR_EL1`)
- Bootloader DTB pointer capture and allocation-free FDT validation
- Bounded FDT traversal and physical RAM range parsing
- ASID-based address-space isolation and an ASID-switched scheduler
- `.nmod` v1 model loading with a two-layer `int8` MLP inference self-test
- Standard QEMU `-dtb` handoff in CI with GitHub Actions build and boot smoke tests

## Architecture Overview

| Path | Responsibility |
| --- | --- |
| `src/boot.S` | AArch64 entry point, early stack setup, and EL1 exception vectors |
| `src/main.rs` | Kernel bootstrap, PL011 UART output, exception diagnostics, and boot self-tests |
| `src/fdt.rs` | Bounds-checked, allocation-free FDT parser and RAM range discovery |
| `src/model.rs` | `.nmod` v1 parser, CRC32 validation, and two-layer `int8` MLP inference |
| `linker.ld` | Physical kernel memory layout and section symbols |
| `tests/` | Host-side unit tests for FDT parsing, scheduling, and model loading |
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
- [x] **Milestone 05:** Physical frame allocator (4 KiB bitmap) and 3-tier kernel heap (`GlobalAlloc`)
- [x] **Milestone 06:** EL1 stage-1 MMU (2 MiB L2 + dynamic 4 KiB L3 pool) and TLB invalidation
- [x] **Milestone 07:** EL0 sandbox, `SVC` syscall gate, and trapped `EC=0x24` fault isolation
- [x] **Milestone 08:** Isolated `int8` quantized AI classifier (`SAFE/WARN/BLOCK`) in EL0
- [x] **Milestone 09:** GICv2 and ARM Generic Physical Timer (`PPI 30`) IRQ support
- [x] **Milestone 10:** Preemptive EL0 AI sandbox watchdog (3-tick termination)
- [x] **Milestone 11:** ASID isolation between task address spaces
- [x] **Milestone 12:** ASID-switched scheduler
- [x] **Milestone 13:** `.nmod` v1 model loader and two-layer `int8` MLP

## Security & Current Limitations

Nova-os demonstrates ASID-based address-space isolation, but does **not** yet provide a production security model, filesystem, or networking. It is intended for research, CI testing, and architecture bring-up in emulation.

## License

Licensed under **Apache-2.0**. *(See `LICENSE` for details.)*
