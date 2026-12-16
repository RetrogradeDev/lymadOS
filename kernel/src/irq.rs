use core::{
    arch::global_asm,
    sync::atomic::{AtomicBool, Ordering},
};

use crate::{
    drivers::apic::end_interrupt,
    tasks::{SCHEDULER, switch::install_current_kernel_stack},
};

global_asm!(include_str!("reg_macros.S"));

/// Pending-IRQ bitfield
pub static PENDING_IRQS: [AtomicBool; 16] = [const { AtomicBool::new(false) }; 16];

// Generic device IRQ entry

/// IRQ number written by each device stub before entering generic_irq_entry.
static mut CURRENT_IRQ_NUM: u8 = 0;

/// Shared keyboard/mouse entry. Saves the actual interrupted frame on the
/// current task's stack, wakes waiters, and switches by returning a new RSP.
#[unsafe(naked)]
pub extern "C" fn generic_irq_entry() {
    core::arch::naked_asm!(
        "PUSH_REGS",
        "movzx rsi, byte ptr [rip + {irq_num}]",
        "cld",
        "and rsp, -16",
        "call {handler}",

        "mov rsp, rax",
        "POP_REGS",

        "iretq",
        irq_num = sym CURRENT_IRQ_NUM,
        handler = sym irq_handler_c,
    );
}

/// Called from generic_irq_entry with interrupts disabled.
#[unsafe(no_mangle)]
pub extern "C" fn irq_handler_c(interrupted_rsp: u64, irq_num: u64) -> u64 {
    let irq = irq_num as u8;

    let (next_rsp, next_stack_top) = {
        let mut scheduler = SCHEDULER.try_lock().unwrap();
        let woke = scheduler.wake_irq(irq);

        if !woke {
            if let Some(pending) = PENDING_IRQS.get(irq as usize) {
                pending.store(true, Ordering::Relaxed);
            }
            (interrupted_rsp, None)
        } else if scheduler.is_initialized() {
            let next_rsp = scheduler.schedule(interrupted_rsp);
            let stack_top = scheduler
                .current_kernel_stack_top()
                .expect("scheduler selected a task without a kernel stack");
            (next_rsp, Some(stack_top))
        } else {
            (interrupted_rsp, None)
        }
    };

    if let Some(stack_top) = next_stack_top {
        install_current_kernel_stack(stack_top);
    }

    end_interrupt();
    next_rsp
}

/// IRQ 1 (PS/2 keyboard) stub.
#[unsafe(naked)]
pub extern "C" fn keyboard_irq_entry() {
    core::arch::naked_asm!(
        "mov byte ptr [rip + {irq_num}], 1",
        "jmp {generic}",
        irq_num = sym CURRENT_IRQ_NUM,
        generic = sym generic_irq_entry,
    );
}

/// IRQ 12 (PS/2 mouse) stub.
#[unsafe(naked)]
pub extern "C" fn mouse_irq_entry() {
    core::arch::naked_asm!(
        "mov byte ptr [rip + {irq_num}], 12",
        "jmp {generic}",
        irq_num = sym CURRENT_IRQ_NUM,
        generic = sym generic_irq_entry,
    );
}
