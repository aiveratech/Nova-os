use core::sync::atomic::{AtomicU64, Ordering};

pub const SYS_WRITE: u64 = 1;
pub const SYS_EXIT: u64 = 2;
pub const SYS_REPORT_RESULT: u64 = 3;
pub const SYS_GET_INPUT: u64 = 4;
pub const SYS_YIELD: u64 = 5;
pub const SYS_IPC_SEND: u64 = 6;
pub const SYS_IPC_RECEIVE: u64 = 7;

pub const RESULT_EXIT: u64 = 1;
pub const RESULT_FAULT: u64 = 2;
pub const ERR_NOT_SCHEDULER: u64 = u64::MAX - 3;

const EC_SVC_AARCH64: u64 = 0x15;

static USER_BASE: AtomicU64 = AtomicU64::new(0);
static USER_END: AtomicU64 = AtomicU64::new(0);

static LAST_EXIT_CODE: AtomicU64 = AtomicU64::new(0);
static AI_DATA_PTR: AtomicU64 = AtomicU64::new(0);
static LAST_AI_CLASS: AtomicU64 = AtomicU64::new(u64::MAX);
static LAST_AI_SCORE: AtomicU64 = AtomicU64::new(0);
static LAST_FAULT_ESR: AtomicU64 = AtomicU64::new(0);
static LAST_FAULT_FAR: AtomicU64 = AtomicU64::new(0);
static LAST_FAULT_ELR: AtomicU64 = AtomicU64::new(0);

#[repr(C)]
#[derive(Clone, Copy)]
pub struct TrapFrame {
    pub x: [u64; 31],
    pub elr: u64,
    pub spsr: u64,
    pub sp_el0: u64,
    pub esr: u64,
    pub far: u64,
}

impl TrapFrame {
    pub const fn empty() -> Self {
        Self {
            x: [0; 31],
            elr: 0,
            spsr: 0,
            sp_el0: 0,
            esr: 0,
            far: 0,
        }
    }
}

pub fn set_user_window(base: u64, end: u64) {
    USER_BASE.store(base, Ordering::Release);
    USER_END.store(end, Ordering::Release);
}

pub fn set_ai_data_ptr(ptr: u64) {
    AI_DATA_PTR.store(ptr, Ordering::Release);
}

pub fn last_ai_result() -> (u64, i64) {
    (
        LAST_AI_CLASS.load(Ordering::Acquire),
        LAST_AI_SCORE.load(Ordering::Acquire) as i64,
    )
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
    let Some(range_end) = ptr.checked_add(len) else {
        return false;
    };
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
                    let bytes =
                        unsafe { core::slice::from_raw_parts(ptr as *const u8, len as usize) };
                    crate::write_uart_bytes(bytes);
                    frame.x[0] = len;
                } else {
                    frame.x[0] = u64::MAX;
                }
                return 0;
            }
            SYS_EXIT => {
                LAST_EXIT_CODE.store(frame.x[0], Ordering::Release);
                if crate::scheduler::is_active() && crate::scheduler::exit_current(frame) {
                    return 0;
                }
                return RESULT_EXIT;
            }
            SYS_REPORT_RESULT => {
                LAST_AI_CLASS.store(frame.x[0], Ordering::Release);
                LAST_AI_SCORE.store(frame.x[1], Ordering::Release);
                frame.x[0] = 0;
                return 0;
            }
            SYS_GET_INPUT => {
                frame.x[0] = AI_DATA_PTR.load(Ordering::Acquire);
                return 0;
            }
            SYS_YIELD => {
                if crate::scheduler::is_active() {
                    crate::scheduler::yield_current(frame);
                } else {
                    frame.x[0] = ERR_NOT_SCHEDULER;
                }
                return 0;
            }
            SYS_IPC_SEND => {
                if crate::scheduler::is_active() {
                    crate::scheduler::send(frame, frame.x[0], frame.x[1]);
                } else {
                    frame.x[0] = ERR_NOT_SCHEDULER;
                }
                return 0;
            }
            SYS_IPC_RECEIVE => {
                if crate::scheduler::is_active() {
                    crate::scheduler::receive(frame);
                } else {
                    frame.x[0] = ERR_NOT_SCHEDULER;
                }
                return 0;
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
    if crate::scheduler::is_active() && crate::scheduler::fault_current(frame) {
        return 0;
    }
    RESULT_FAULT
}
