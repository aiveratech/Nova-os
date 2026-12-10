# NOVA OS

AI-centered mobile operating-system research project. The first milestone is a freestanding AArch64 Rust kernel booting under QEMU.

> Status: experimental bootstrap scaffold. This is not a phone-ready operating system.

## Milestone 01
- AArch64 Rust kernel entry point
- PL011 UART serial output on QEMU `virt`
- Linker script and reproducible build
- GitHub Actions build and QEMU boot smoke test

## Build
Install Rust stable, then:

```sh
rustup target add aarch64-unknown-none
cargo build --release
qemu-system-aarch64 -machine virt -cpu cortex-a57 -m 512M -nographic -kernel target/aarch64-unknown-none/release/nova-kernel
```

Expected serial output:
```
NOVA OS
Kernel: AArch64 Rust bootstrap
Milestone 01: first boot
```

## Hardware warning
This targets QEMU's generic ARM64 `virt` machine only. It is not compatible with the Redmi 14C yet. Do not flash this kernel to a phone. A physical device requires a device-specific boot chain, device tree, vendor drivers, power/clock setup, display, touch, storage and connectivity support.

## Layout
- `src/boot.S`: AArch64 entry and stack setup
- `src/main.rs`: Rust kernel and PL011 UART
- `linker.ld`: kernel memory layout
- `.github/workflows/kernel.yml`: CI build and boot check

The kernel currently has no process isolation, filesystem, networking, or production security model. Run it only in the intended emulator.
