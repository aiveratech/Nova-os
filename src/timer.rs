use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};

const GICD_BASE: usize = 0x0800_0000;
const GICC_BASE: usize = 0x0801_0000;
const TIMER_IRQ: u32 = 30; // Non-secure physical timer (PPI 30)

static TICK_COUNT: AtomicU64 = AtomicU64::new(0);
static INTERVAL: AtomicU64 = AtomicU64::new(0);

pub fn ticks() -> u64 {
    TICK_COUNT.load(Ordering::Acquire)
}

pub fn init(period_ms: u64) {
    let freq: u64;
    unsafe { asm!("mrs {}, CNTFRQ_EL0", out(reg) freq, options(nomem, nostack)); }
    let interval = (freq / 1000).max(1) * period_ms;
    INTERVAL.store(interval, Ordering::Release);
    TICK_COUNT.store(0, Ordering::Release);

    unsafe {
        // GICv2 Distributor: enable group 0, enable PPI 30
        core::ptr::write_volatile((GICD_BASE + 0x000) as *mut u32, 1);
        core::ptr::write_volatile((GICD_BASE + 0x100) as *mut u32, 1 << TIMER_IRQ);
        // GICv2 CPU Interface: priority mask 0xFF, enable signaling
        core::ptr::write_volatile((GICC_BASE + 0x004) as *mut u32, 0xFF);
        core::ptr::write_volatile((GICC_BASE + 0x000) as *mut u32, 1);
        // Arm physical timer
        asm!("msr CNTP_TVAL_EL0, {}", in(reg) interval, options(nomem, nostack));
        asm!("msr CNTP_CTL_EL0, {}", in(reg) 1u64, options(nomem, nostack));
    }
}

pub fn handle_irq() {
    unsafe {
        let iar = core::ptr::read_volatile((GICC_BASE + 0x00C) as *const u32);
        let id = iar & 0x3FF;
        if id == TIMER_IRQ {
            TICK_COUNT.fetch_add(1, Ordering::Release);
            let interval = INTERVAL.load(Ordering::Acquire);
            asm!("msr CNTP_TVAL_EL0, {}", in(reg) interval, options(nomem, nostack));
        }
        core::ptr::write_volatile((GICC_BASE + 0x010) as *mut u32, iar);
    }
}
