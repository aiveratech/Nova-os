#![no_std]
#![no_main]

use core::arch::global_asm;
use core::panic::PanicInfo;
use core::ptr::{read_volatile, write_volatile};

global_asm!(include_str!("boot.S"));

unsafe extern "C" {
    fn install_exception_vectors();
}

const PL011_BASE: usize = 0x0900_0000;
const UART_DR: usize = PL011_BASE;
const UART_FR: usize = PL011_BASE + 0x18;
const UART_FR_TXFF: u32 = 1 << 5;

struct Uart;

impl Uart {
    fn write_byte(&mut self, byte: u8) {
        unsafe {
            while read_volatile(UART_FR as *const u32) & UART_FR_TXFF != 0 {
                core::hint::spin_loop();
            }
            write_volatile(UART_DR as *mut u32, byte as u32);
        }
    }

    fn write_str(&mut self, value: &str) {
        for byte in value.bytes() {
            if byte == b'\n' {
                self.write_byte(b'\r');
            }
            self.write_byte(byte);
        }
    }

    fn write_hex(&mut self, value: u64) {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        self.write_str("0x");
        for shift in (0..16).rev() {
            self.write_byte(HEX[((value >> (shift * 4)) & 0xF) as usize]);
        }
    }
}

#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    let mut uart = Uart;
    uart.write_str("\nNOVA OS\n");
    uart.write_str("Kernel: AArch64 Rust bootstrap\n");
    uart.write_str("Milestone 02: exception vectors installed\n");

    let current_el: u64;
    unsafe {
        core::arch::asm!("mrs {}, CurrentEL", out(reg) current_el, options(nomem, nostack));
        install_exception_vectors();
    }
    let el = (current_el >> 2) & 0b11;
    uart.write_str("CPU exception level: EL");
    uart.write_byte(b'0' + el as u8);
    uart.write_str("\nException vector base: VBAR_EL1\n");

    loop {
        unsafe { core::arch::asm!("wfe", options(nomem, nostack)); }
    }
}

#[no_mangle]
pub extern "C" fn exception_rust_handler(esr: u64, far: u64, elr: u64) -> ! {
    let mut uart = Uart;
    uart.write_str("\nNOVA OS EXCEPTION\n");
    uart.write_str("ESR_EL1: ");
    uart.write_hex(esr);
    uart.write_str("\nFAR_EL1: ");
    uart.write_hex(far);
    uart.write_str("\nELR_EL1: ");
    uart.write_hex(elr);
    uart.write_str("\nSystem halted.\n");
    loop {
        unsafe { core::arch::asm!("wfe", options(nomem, nostack)); }
    }
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    let mut uart = Uart;
    uart.write_str("\nNOVA OS PANIC\n");
    loop {
        unsafe { core::arch::asm!("wfe", options(nomem, nostack)); }
    }
}
