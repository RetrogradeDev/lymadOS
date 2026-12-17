// Interrupt entry and task context switching

use crate::drivers::apic::end_interrupt;
use crate::tasks::SCHEDULER;
use core::arch::global_asm;

global_asm!(include_str!("../reg_macros.S"));

/// Kernel stack top used by the SYSCALL entry stub. Updated whenever the
/// scheduler changes the current task.
#[unsafe(no_mangle)]
pub static mut CURRENT_KERNEL_STACK: u64 = 0;

pub fn install_current_kernel_stack(stack_top: u64) {
    unsafe {
        CURRENT_KERNEL_STACK = stack_top;
    }

    crate::gdt::set_rsp0(stack_top);
}

fn schedule_from_interrupt(interrupted_rsp: u64) -> (u64, Option<u64>) {
    let mut scheduler = SCHEDULER.try_lock().unwrap();

    if !scheduler.is_initialized() {
        return (interrupted_rsp, None);
    }

    let next_rsp = scheduler.schedule(interrupted_rsp);
    let next_stack_top = scheduler
        .current_kernel_stack_top()
        .expect("scheduler selected a task without a kernel stack");

    (next_rsp, Some(next_stack_top))
}

/// LAPIC timer handler. Receives the actual saved RSP and returns the RSP to
/// restore. It is called with interrupts disabled by the interrupt gate.
#[unsafe(no_mangle)]
pub extern "C" fn timer_tick(interrupted_rsp: u64) -> u64 {
    let (next_rsp, next_stack_top) = schedule_from_interrupt(interrupted_rsp);

    if let Some(stack_top) = next_stack_top {
        install_current_kernel_stack(stack_top);
    }

    end_interrupt();
    next_rsp
}

/// Software-yield handler
#[unsafe(no_mangle)]
pub extern "C" fn yield_tick(interrupted_rsp: u64) -> u64 {
    let (next_rsp, next_stack_top) = schedule_from_interrupt(interrupted_rsp);

    if let Some(stack_top) = next_stack_top {
        install_current_kernel_stack(stack_top);
    }

    next_rsp
}

/// Timer interrupt entry. The CPU has already pushed an interrupt frame. The
/// number of hardware-pushed words depends on the interrupted privilege level;
/// this stub deliberately does not inspect or copy those words.
#[unsafe(naked)]
pub extern "C" fn timer_interrupt_entry() {
    core::arch::naked_asm!(
        "PUSH_REGS",

        "cld",
        // Align the temporary call stack for the System V ABI. The saved frame
        // remains above this aligned RSP on the task's own stack.
        "and rsp, -16",
        "call {handler}",

        // RAX contains the next task's saved RSP.
        "mov rsp, rax",
        "POP_REGS",

        "iretq",
        handler = sym timer_tick,
    );
}

/// Ring-0 software interrupt used to yield after a task marks itself sleeping.
/// It has the same stack-save path as the timer interrupt, but no APIC EOI.
#[unsafe(naked)]
pub extern "C" fn yield_interrupt_entry() {
    core::arch::naked_asm!(
        "PUSH_REGS",

        "cld",
        "and rsp, -16",
        "call {handler}",

        "mov rsp, rax",
        "POP_REGS",

        "iretq",
        handler = sym yield_tick,
    );
}

/// Enter the first task from the boot stack. The initial context has the same
/// layout as a context produced by the interrupt stubs, so the restore path is
/// identical. Interrupts must remain disabled until iretq enters the task.
///
/// # Safety
/// first task and it's context need to be valid and interrupts must remain disabled.
pub unsafe fn switch_to_first_task() -> ! {
    use crate::tasks::{scheduler::with_scheduler, task::TaskType};
    use core::arch::asm;

    let (saved_rsp, stack_top, task_type) = with_scheduler(|scheduler| {
        (
            scheduler.current_saved_rsp().expect("No task to run"),
            scheduler
                .current_kernel_stack_top()
                .expect("No kernel stack"),
            scheduler.current_task_type().expect("No task type"),
        )
    });

    install_current_kernel_stack(stack_top);

    let data_selector = match task_type {
        TaskType::User => crate::gdt::GDT.1.user_data.0 | 3,
        TaskType::Kernel => crate::gdt::GDT.1.data.0,
    };

    // Set flat data selectors appropriate for the first task. RAX is used as
    // scratch here; all general-purpose registers are restored immediately
    // afterwards from the task's saved stack.
    unsafe {
        asm!(
            "mov ax, {selector:x}",
            "mov ds, ax",
            "mov es, ax",
            "mov fs, ax",
            "mov gs, ax",
            selector = in(reg) data_selector as u64,
            out("rax") _,
            options(nomem, nostack, preserves_flags),
        );

        asm!(
            "mov rsp, {saved_rsp}",
            "POP_REGS",
            "iretq",
            saved_rsp = in(reg) saved_rsp,
            options(noreturn),
        );
    }
}
