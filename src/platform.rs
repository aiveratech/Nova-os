#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Board {
    QemuVirt,
    Rpi4,
    Rpi5,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoardConfig {
    pub name: &'static str,
    pub uart_base: usize,
    pub gic_dist_base: usize,
    pub gic_cpu_base: usize,
}

pub const QEMU_VIRT_CONFIG: BoardConfig = BoardConfig {
    name: "QEMU virt",
    uart_base: 0x0900_0000,
    gic_dist_base: 0x0800_0000,
    gic_cpu_base: 0x0801_0000,
};

pub const RPI4_CONFIG: BoardConfig = BoardConfig {
    name: "Raspberry Pi 4 (BCM2711)",
    uart_base: 0xFE20_1000,
    gic_dist_base: 0xFF84_1000,
    gic_cpu_base: 0xFF84_2000,
};

pub const RPI5_CONFIG: BoardConfig = BoardConfig {
    name: "Raspberry Pi 5 (BCM2712/RP1)",
    uart_base: 0x10_7D00_1000,
    gic_dist_base: 0x10_7FFF_9000,
    gic_cpu_base: 0x10_7FFF_A000,
};

pub const fn config_for(board: Board) -> &'static BoardConfig {
    match board {
        Board::QemuVirt => &QEMU_VIRT_CONFIG,
        Board::Rpi4 => &RPI4_CONFIG,
        Board::Rpi5 => &RPI5_CONFIG,
    }
}

pub fn detect_from_compatible(s: &str) -> Board {
    if s.contains("brcm,bcm2712") {
        Board::Rpi5
    } else if s.contains("brcm,bcm2711") {
        Board::Rpi4
    } else {
        Board::QemuVirt
    }
}

pub fn run_self_test() -> bool {
    detect_from_compatible("qemu,virt") == Board::QemuVirt
        && detect_from_compatible("brcm,bcm2711") == Board::Rpi4
        && detect_from_compatible("brcm,bcm2712") == Board::Rpi5
        && config_for(Board::QemuVirt).uart_base == 0x0900_0000
        && config_for(Board::QemuVirt).gic_dist_base == 0x0800_0000
        && config_for(Board::QemuVirt).gic_cpu_base == 0x0801_0000
        && config_for(Board::Rpi4).uart_base == 0xFE20_1000
        && config_for(Board::Rpi4).gic_dist_base == 0xFF84_1000
        && config_for(Board::Rpi4).gic_cpu_base == 0xFF84_2000
        && config_for(Board::Rpi5).uart_base == 0x10_7D00_1000
        && config_for(Board::Rpi5).gic_dist_base == 0x10_7FFF_9000
        && config_for(Board::Rpi5).gic_cpu_base == 0x10_7FFF_A000
}
