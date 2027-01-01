# Raspberry Pi ARM64 bring-up

## Boot files

For a Raspberry Pi 4 or Raspberry Pi 5, place the ARM64 kernel image on the
boot partition as `kernel8.img` and configure `config.txt` with:

```ini
arm_64bit=1
enable_uart=1
```

The platform layer currently defines board profiles for QEMU `virt`, BCM2711
(Raspberry Pi 4), and BCM2712/RP1 (Raspberry Pi 5). These are configuration
profiles only; the existing kernel boot path still uses the QEMU `virt`
peripherals and does not yet select a profile from the boot device tree.

## Validation status

- **QEMU `virt`:** The existing kernel boot and serial smoke test are exercised
  in CI. Host tests also check the QEMU profile constants and board-selection
  self-test; this does not exercise the new profile through MMIO.
- **Raspberry Pi 4 and Raspberry Pi 5:** The compatible-string selection and
  profile constants are host-tested only. Booting, UART output, GIC operation,
  and the listed addresses have **not been tested on physical hardware**.

Physical-board support still requires device-tree integration, board-specific
boot setup, and validation on the target hardware.
