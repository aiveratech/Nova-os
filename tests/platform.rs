#[path = "../src/platform.rs"]
mod platform;

use platform::{config_for, detect_from_compatible, Board};

#[test]
fn detects_qemu_virt_and_unknown_fallback() {
    assert_eq!(detect_from_compatible("qemu,virt"), Board::QemuVirt);
    assert_eq!(detect_from_compatible("vendor,unknown"), Board::QemuVirt);
}

#[test]
fn detects_raspberry_pi_4() {
    assert_eq!(detect_from_compatible("brcm,bcm2711"), Board::Rpi4);
    assert_eq!(config_for(Board::Rpi4).uart_base, 0xFE20_1000);
}

#[test]
fn detects_raspberry_pi_5() {
    assert_eq!(detect_from_compatible("brcm,bcm2712"), Board::Rpi5);
    assert_eq!(config_for(Board::Rpi5).uart_base, 0x10_7D00_1000);
}

#[test]
fn self_test_checks_all_profiles() {
    assert!(platform::run_self_test());
}
