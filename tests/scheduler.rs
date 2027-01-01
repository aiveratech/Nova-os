#[path = "../src/scheduler.rs"]
mod scheduler;
#[allow(dead_code)]
#[path = "../src/syscall.rs"]
mod syscall;

fn trap(nr: u64, arg0: u64, arg1: u64, pc: u64) -> syscall::TrapFrame {
    let mut frame = syscall::TrapFrame::empty();
    frame.x[8] = nr;
    frame.x[0] = arg0;
    frame.x[1] = arg1;
    frame.elr = pc;
    frame.sp_el0 = if pc >= 0x2000 { 0x9000 } else { 0x8000 };
    frame.esr = 0x15 << 26;
    frame
}

#[test]
fn round_robin_capability_ipc_and_blocked_receiver() {
    assert!(!scheduler::start(&[]));
    let invalid = [scheduler::TaskSpec {
        entry: 0x1002,
        stack_top: 0x8000,
        endpoint: 0x11,
        send_mask: 0,
    }];
    assert!(!scheduler::start(&invalid));

    let specs = [
        scheduler::TaskSpec {
            entry: 0x1000,
            stack_top: 0x8000,
            endpoint: 0x11,
            send_mask: 0b10,
        },
        scheduler::TaskSpec {
            entry: 0x2000,
            stack_top: 0x9000,
            endpoint: 0x22,
            send_mask: 0b01,
        },
    ];
    assert!(scheduler::start(&specs));

    let mut frame = trap(syscall::SYS_IPC_SEND, 0x33, 99, 0x1004);
    assert_eq!(syscall::lower_el_sync_handler(&mut frame), 0);
    assert_eq!(frame.x[0], scheduler::ERR_CAPABILITY);

    let mut frame = trap(syscall::SYS_IPC_SEND, 0x22, 40, 0x1008);
    assert_eq!(syscall::lower_el_sync_handler(&mut frame), 0);
    assert_eq!(frame.x[0], 0);

    let mut frame = trap(syscall::SYS_IPC_SEND, 0x22, 99, 0x100c);
    assert_eq!(syscall::lower_el_sync_handler(&mut frame), 0);
    assert_eq!(frame.x[0], scheduler::ERR_MAILBOX_FULL);

    let mut frame = trap(syscall::SYS_YIELD, 0, 0, 0x1010);
    assert_eq!(syscall::lower_el_sync_handler(&mut frame), 0);
    assert_eq!(frame.elr, 0x2000);
    assert_eq!(frame.sp_el0, 0x9000);

    let mut frame = trap(syscall::SYS_IPC_RECEIVE, 0, 0, 0x2004);
    assert_eq!(syscall::lower_el_sync_handler(&mut frame), 0);
    assert_eq!(frame.x[0], 40);

    let mut frame = trap(syscall::SYS_IPC_RECEIVE, 0, 0, 0x2008);
    assert_eq!(syscall::lower_el_sync_handler(&mut frame), 0);
    assert_eq!(frame.elr, 0x1010);
    assert_eq!(frame.sp_el0, 0x8000);

    let mut frame = trap(syscall::SYS_IPC_SEND, 0x22, 41, 0x1014);
    assert_eq!(syscall::lower_el_sync_handler(&mut frame), 0);
    assert_eq!(frame.elr, 0x2008);
    assert_eq!(frame.x[0], 41);

    let mut frame = trap(syscall::SYS_IPC_SEND, 0x11, 42, 0x2010);
    assert_eq!(syscall::lower_el_sync_handler(&mut frame), 0);
    assert_eq!(frame.elr, 0x2010);
    assert_eq!(frame.x[0], 0);

    let mut frame = trap(syscall::SYS_EXIT, 0, 0, 0x2014);
    assert_eq!(syscall::lower_el_sync_handler(&mut frame), 0);
    assert_eq!(frame.elr, 0x1014);

    let mut frame = trap(syscall::SYS_IPC_RECEIVE, 0, 0, 0x1018);
    assert_eq!(syscall::lower_el_sync_handler(&mut frame), 0);
    assert_eq!(frame.x[0], 42);

    let mut frame = trap(syscall::SYS_EXIT, 0, 0, 0x101c);
    assert_eq!(
        syscall::lower_el_sync_handler(&mut frame),
        syscall::RESULT_EXIT
    );
    assert!(!scheduler::is_active());

    let lone_task = [scheduler::TaskSpec {
        entry: 0x3000,
        stack_top: 0xa000,
        endpoint: 0x33,
        send_mask: 0,
    }];
    assert!(scheduler::start(&lone_task));
    let mut frame = trap(syscall::SYS_IPC_RECEIVE, 0, 0, 0x3004);
    assert_eq!(syscall::lower_el_sync_handler(&mut frame), 0);
    assert_eq!(frame.x[0], scheduler::ERR_DEADLOCK);
    let mut frame = trap(syscall::SYS_EXIT, 0, 0, 0x3008);
    assert_eq!(
        syscall::lower_el_sync_handler(&mut frame),
        syscall::RESULT_EXIT
    );
    assert!(!scheduler::is_active());
}

fn write_uart_bytes(_bytes: &[u8]) {}
