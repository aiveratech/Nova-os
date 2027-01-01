use core::sync::atomic::{AtomicU64, Ordering};

pub const SYS_WRITE: u64 = 1;
pub const SYS_EXIT: u64 = 2;

pub const RESULT_EXIT: u64 = 1;
pub const RESULT_FAULT: u64 = 2;

const EC_SVC_AARCH64: u64 = 0x15;

static USER_BASE: AtomicU64 = AtomicU64::new(0);
static USER_END: AtomicU64 = AtomicU64::new(0);

static LAST_EXIT_CODE: AtomicU64 = AtomicU64::new(0);
static LAST_FAULT_ESR: AtomicU64 = AtomicU64::new(0);
static LAST_FAULT_FAR: AtomicU64 = AtomicU64::new(0);
static LAST_FAULT_ELR: AtomicU64 = AtomicU64::new(0);

#[repr(C)]
pub struct TrapFrame {
    pub x: [u64; 31],
    pub elr: u64,
    pub spsr: u64,
    pub sp_el0: u64,
    pub esr: u64,
    pub far: u64,
}

pub fn set_user_window(base: u64, end: u64) {
    USER_BASE.store(base, Ordering::Release);
    USER_END.store(end, Ordering::Release);
}

pub fn last_exit_code() -> u64 {
    LAST_EXIT_CODE.load(Ordering::Acquire)
}

pub fn last_fault() -> (u64, u64, u64) {
    (
        LAST_FAULT_ESR.load(Ordering::Acquire),
        LAST_FAULT_FAR.load(Ordering::Acquire),
        LAST_FAULT_ELR.load(Ordering::Acquire),
    )
}

fn is_valid_user_range(ptr: u64, len: u64) -> bool {
    let base = USER_BASE.load(Ordering::Acquire);
    let end = USER_END.load(Ordering::Acquire);
    let Some(range_end) = ptr.checked_add(len) else { return false; };
    ptr >= base && range_end <= end
}

#[no_mangle]
pub extern "C" fn lower_el_sync_handler(frame: &mut TrapFrame) -> u64 {
    let ec = (frame.esr >> 26) & 0x3f;
    if ec == EC_SVC_AARCH64 {
        let nr = frame.x[8];
        match nr {
            SYS_WRITE => {
                let ptr = frame.x[0];
                let len = frame.x[1];
                if len <= 4096 && is_valid_user_range(ptr, len) {
                    let bytes = unsafe {
                        core::slice::from_raw_parts(ptr as *const u8, len as usize)
                    };
                    crate::write_uart_bytes(bytes);
                    frame.x[0] = len;
                } else {
                    frame.x[0] = u64::MAX;
                }
                return 0;
            }
            SYS_EXIT => {
                LAST_EXIT_CODE.store(frame.x[0], Ordering::Release);
                return RESULT_EXIT;
            }
            _ => {
                frame.x[0] = u64::MAX;
                return 0;
            }
        }
    }

    LAST_FAULT_ESR.store(frame.esr, Ordering::Release);
    LAST_FAULT_FAR.store(frame.far, Ordering::Release);
    LAST_FAULT_ELR.store(frame.elr, Ordering::Release);
    RESULT_FAULT
}
