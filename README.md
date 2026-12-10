# NOVA OS

AI-centered mobile operating-system research project. The kernel is a freestanding AArch64 Rust/Assembly prototype.

> Status: experimental kernel bootstrap. This is not a phone-ready operating system.

## Current milestone
- AArch64 Rust kernel entry point and stack setup
- PL011 UART serial output on QEMU `virt`
- EL1 exception vector table (2 KiB aligned)
- Fatal exception diagnostics for ESR_EL1, FAR_EL1 and ELR_EL1
- Bootloader DTB pointer capture and allocation-free FDT validation\n- QEMU CI explicitly loads its generated DTB at the documented test RAM address
- GitHub Actions build and QEMU boot smoke test

## Build
Install Rust stable, then:

```sh
rustup target add aarch64-unknown-none
cargo build --release
qemu-system-aarch64 -machine virt -cpu cortex-a57 -m 512M -nographic -kernel target/aarch64-unknown-none/release/nova-kernel
```

Expected serial output includes:
```
NOVA OS
Kernel: AArch64 Rust bootstrap
Milestone 04: physical RAM discovery
CPU exception level: EL1
Exception vector base: VBAR_EL1\nFDT: valid\nMemory nodes: 1
```

## Hardware warning
This targets QEMU's generic ARM64 `virt` machine only. It is not compatible with the Redmi 14C yet. Do not flash this kernel to a phone. A physical device requires a device-specific boot chain, device tree, vendor drivers, power/clock setup, display, touch, storage and connectivity support.

## Layout
- `src/boot.S`: AArch64 entry, stack setup and exception vectors
- `src/main.rs`: Rust kernel, PL011 UART, exception diagnostics and DTB reporting\n- `src/fdt.rs`: bounds-checked FDT scanner and RAM range parser
- `linker.ld`: kernel memory layout
- `.github/workflows/kernel.yml`: CI build and boot check

The kernel currently has no process isolation, filesystem, networking, or production security model. Run it only in the intended emulator.
