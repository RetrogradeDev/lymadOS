// Interrupt entry and task context switching

use crate::drivers::apic::end_interrupt;
use crate::irq::PENDING_IRQS;
use crate::tasks::SCHEDULER;
use core::sync::atomic::Ordering;

#[unsafe(no_mangle)]
pub static mut DEBUG_RESTORED_RSP: u64 = 0;

#[unsafe(no_mangle)]
pub static mut DEBUG_IDLE_ENTRY_RSP: u64 = 0;

/// Kernel stack top used by the SYSCALL entry stub. Updated whenever the
/// scheduler changes the current task.
#[unsafe(no_mangle)]
pub static mut CURRENT_KERNEL_STACK: u64 = 0;

fn install_current_kernel_stack(stack_top: u64) {
    let current_stack_addr = core::ptr::addr_of!(CURRENT_KERNEL_STACK) as u64;

    let tss_rsp0_addr = crate::gdt::rsp0_field_address();

    crate::serial_println!("Installing kernel stack: {:#x}", stack_top);

    crate::serial_println!("CURRENT_KERNEL_STACK address: {:#x}", current_stack_addr);

    crate::serial_println!("TSS.RSP0 address: {:#x}", tss_rsp0_addr);

    unsafe {
        CURRENT_KERNEL_STACK = stack_top;
    }

    crate::serial_println!("CURRENT_KERNEL_STACK write OK");

    crate::gdt::set_rsp0(stack_top);

    crate::serial_println!("TSS.RSP0 write OK");
}

fn schedule_from_interrupt(interrupted_rsp: u64) -> (u64, Option<u64>) {
    let mut scheduler = SCHEDULER.lock();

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
        "push rax",
        "push rbx",
        "push rcx",
        "push rdx",
        "push rsi",
        "push rdi",
        "push rbp",
        "push r8",
        "push r9",
        "push r10",
        "push r11",
        "push r12",
        "push r13",
        "push r14",
        "push r15",
        // First argument is the address of the complete saved register frame.
        "mov rdi, rsp",
        "cld",
        // Align the temporary call stack for the System V ABI. The saved frame
        // remains above this aligned RSP on the task's own stack.
        "and rsp, -16",
        "call {handler}",
        // RAX contains the next task's saved RSP.
        "mov rsp, rax",

        "mov qword ptr [rip + {restored_rsp}], rsp",

        "pop r15",
        "pop r14",
        "pop r13",
        "pop r12",
        "pop r11",
        "pop r10",
        "pop r9",
        "pop r8",
        "pop rbp",
        "pop rdi",
        "pop rsi",
        "pop rdx",
        "pop rcx",
        "pop rbx",
        "pop rax",
        "iretq",
        handler = sym timer_tick,
        restored_rsp = sym DEBUG_RESTORED_RSP,
    );
}

/// Ring-0 software interrupt used to yield after a task marks itself sleeping.
/// It has the same stack-save path as the timer interrupt, but no APIC EOI.
#[unsafe(naked)]
pub extern "C" fn yield_interrupt_entry() {
    core::arch::naked_asm!(
        "push rax",
        "push rbx",
        "push rcx",
        "push rdx",
        "push rsi",
        "push rdi",
        "push rbp",
        "push r8",
        "push r9",
        "push r10",
        "push r11",
        "push r12",
        "push r13",
        "push r14",
        "push r15",
        "mov rdi, rsp",
        "cld",
        "and rsp, -16",
        "call {handler}",
        "mov rsp, rax",
        "pop r15",
        "pop r14",
        "pop r13",
        "pop r12",
        "pop r11",
        "pop r10",
        "pop r9",
        "pop r8",
        "pop rbp",
        "pop rdi",
        "pop rsi",
        "pop rdx",
        "pop rcx",
        "pop rbx",
        "pop rax",
        "iretq",
        handler = sym yield_tick,
    );
}

/// Enter the first task from the boot stack. The initial context has the same
/// layout as a context produced by the interrupt stubs, so the restore path is
/// identical. Interrupts must remain disabled until iretq enters the task.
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
        TaskType::User => (crate::gdt::GDT.1.user_data.0 | 3) as u16,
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
            "pop r15",
            "pop r14",
            "pop r13",
            "pop r12",
            "pop r11",
            "pop r10",
            "pop r9",
            "pop r8",
            "pop rbp",
            "pop rdi",
            "pop rsi",
            "pop rdx",
            "pop rcx",
            "pop rbx",
            "pop rax",
            "iretq",
            saved_rsp = in(reg) saved_rsp,
            options(noreturn),
        );
    }
}

// ─── Generic device IRQ entry ────────────────────────────────────────────────

/// IRQ number written by each device stub before entering generic_irq_entry.
static mut CURRENT_IRQ_NUM: u8 = 0;

/// Shared keyboard/mouse entry. Saves the actual interrupted frame on the
/// current task's stack, wakes waiters, and switches by returning a new RSP.
#[unsafe(naked)]
pub extern "C" fn generic_irq_entry() {
    core::arch::naked_asm!(
        "push rax",
        "push rbx",
        "push rcx",
        "push rdx",
        "push rsi",
        "push rdi",
        "push rbp",
        "push r8",
        "push r9",
        "push r10",
        "push r11",
        "push r12",
        "push r13",
        "push r14",
        "push r15",
        "mov rdi, rsp",
        "movzx rsi, byte ptr [rip + {irq_num}]",
        "cld",
        "and rsp, -16",
        "call {handler}",
        "mov rsp, rax",
        "pop r15",
        "pop r14",
        "pop r13",
        "pop r12",
        "pop r11",
        "pop r10",
        "pop r9",
        "pop r8",
        "pop rbp",
        "pop rdi",
        "pop rsi",
        "pop rdx",
        "pop rcx",
        "pop rbx",
        "pop rax",
        "iretq",
        irq_num = sym CURRENT_IRQ_NUM,
        handler = sym irq_handler_c,
    );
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

/// Called from generic_irq_entry with interrupts disabled.
#[unsafe(no_mangle)]
pub extern "C" fn irq_handler_c(interrupted_rsp: u64, irq_num: u64) -> u64 {
    let irq = irq_num as u8;

    let (next_rsp, next_stack_top) = {
        let mut scheduler = SCHEDULER.lock();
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
