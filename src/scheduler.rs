use crate::syscall::TrapFrame;

pub const MAX_TASKS: usize = 4;
pub const ERR_CAPABILITY: u64 = u64::MAX;
pub const ERR_MAILBOX_FULL: u64 = u64::MAX - 1;
pub const ERR_DEADLOCK: u64 = u64::MAX - 2;

const UNUSED: u8 = 0;
const RUNNABLE: u8 = 1;
const BLOCKED_RECEIVE: u8 = 2;
const EXITED: u8 = 3;

#[derive(Clone, Copy)]
pub struct TaskSpec {
    pub entry: u64,
    pub stack_top: u64,
    pub endpoint: u64,
    pub send_mask: u8,
}

#[derive(Clone, Copy)]
struct Task {
    frame: TrapFrame,
    endpoint: u64,
    send_mask: u8,
    state: u8,
    has_message: bool,
    message: u64,
}

impl Task {
    const EMPTY: Self = Self {
        frame: TrapFrame::empty(),
        endpoint: 0,
        send_mask: 0,
        state: UNUSED,
        has_message: false,
        message: 0,
    };
}

static mut TASKS: [Task; MAX_TASKS] = [Task::EMPTY; MAX_TASKS];
static mut TASK_COUNT: usize = 0;
static mut CURRENT_TASK: usize = 0;
static mut ACTIVE: bool = false;

fn task_ptr(index: usize) -> *mut Task {
    core::ptr::addr_of_mut!(TASKS)
        .cast::<Task>()
        .wrapping_add(index)
}

pub fn is_active() -> bool {
    unsafe { ACTIVE }
}

pub fn start(specs: &[TaskSpec]) -> bool {
    if specs.is_empty() || specs.len() > MAX_TASKS || is_active() {
        return false;
    }
    let valid_mask = (1u16 << specs.len()) as u8 - 1;
    for (index, spec) in specs.iter().enumerate() {
        if spec.entry == 0
            || spec.entry & 3 != 0
            || spec.stack_top == 0
            || spec.stack_top & 15 != 0
            || spec.endpoint == 0
            || spec.send_mask & !valid_mask != 0
        {
            return false;
        }
        if specs[..index]
            .iter()
            .any(|previous| previous.endpoint == spec.endpoint)
        {
            return false;
        }
    }

    unsafe {
        for index in 0..MAX_TASKS {
            core::ptr::write(task_ptr(index), Task::EMPTY);
        }
        for (index, spec) in specs.iter().enumerate() {
            let mut frame = TrapFrame::empty();
            frame.elr = spec.entry;
            frame.spsr = 0x340;
            frame.sp_el0 = spec.stack_top;
            core::ptr::write(
                task_ptr(index),
                Task {
                    frame,
                    endpoint: spec.endpoint,
                    send_mask: spec.send_mask,
                    state: RUNNABLE,
                    has_message: false,
                    message: 0,
                },
            );
        }
        TASK_COUNT = specs.len();
        CURRENT_TASK = 0;
        ACTIVE = true;
    }
    true
}

pub fn yield_current(frame: &mut TrapFrame) {
    unsafe {
        frame.x[0] = 0;
        let current = task_ptr(CURRENT_TASK);
        (*current).frame = *frame;
        (*current).state = RUNNABLE;
        if !dispatch_next(frame) {
            frame.x[0] = ERR_DEADLOCK;
        }
    }
}

pub fn send(frame: &mut TrapFrame, endpoint: u64, message: u64) {
    unsafe {
        let sender = CURRENT_TASK;
        let sender_task = task_ptr(sender);
        let target = (0..TASK_COUNT).find(|&index| (*task_ptr(index)).endpoint == endpoint);
        let Some(target) = target else {
            frame.x[0] = ERR_CAPABILITY;
            return;
        };
        if (*sender_task).send_mask & (1 << target) == 0 {
            frame.x[0] = ERR_CAPABILITY;
            return;
        }

        let target_task = task_ptr(target);
        if (*target_task).state == EXITED || (*target_task).state == UNUSED {
            frame.x[0] = ERR_CAPABILITY;
            return;
        }
        if (*target_task).has_message {
            frame.x[0] = ERR_MAILBOX_FULL;
            return;
        }

        let wake_receiver = (*target_task).state == BLOCKED_RECEIVE;
        (*target_task).message = message;
        (*target_task).has_message = true;
        if wake_receiver {
            (*target_task).frame.x[0] = message;
            (*target_task).message = 0;
            (*target_task).has_message = false;
            (*target_task).state = RUNNABLE;
        }
        frame.x[0] = 0;
        if target != sender && wake_receiver {
            (*sender_task).frame = *frame;
            (*sender_task).state = RUNNABLE;
            let _ = dispatch_next(frame);
        }
    }
}

pub fn receive(frame: &mut TrapFrame) {
    unsafe {
        let current = task_ptr(CURRENT_TASK);
        if (*current).has_message {
            frame.x[0] = (*current).message;
            (*current).message = 0;
            (*current).has_message = false;
            return;
        }

        (*current).frame = *frame;
        (*current).state = BLOCKED_RECEIVE;
        if !dispatch_next(frame) {
            (*current).state = RUNNABLE;
            frame.x[0] = ERR_DEADLOCK;
        }
    }
}

pub fn exit_current(frame: &mut TrapFrame) -> bool {
    unsafe {
        (*task_ptr(CURRENT_TASK)).state = EXITED;
        if dispatch_next(frame) {
            true
        } else {
            ACTIVE = false;
            false
        }
    }
}

pub fn fault_current(frame: &mut TrapFrame) -> bool {
    exit_current(frame)
}

unsafe fn dispatch_next(frame: &mut TrapFrame) -> bool {
    if TASK_COUNT == 0 {
        return false;
    }
    for offset in 1..=TASK_COUNT {
        let candidate = (CURRENT_TASK + offset) % TASK_COUNT;
        let task = task_ptr(candidate);
        if (*task).state == RUNNABLE {
            CURRENT_TASK = candidate;
            *frame = (*task).frame;
            #[cfg(target_arch = "aarch64")]
            crate::asid::switch_to_slot(candidate);
            return true;
        }
    }
    #[cfg(target_arch = "aarch64")]
    crate::asid::switch_to_kernel();
    false
}
