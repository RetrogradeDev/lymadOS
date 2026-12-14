// Context switch assembly routines
//
// This module provides the low-level assembly for saving and restoring
// CPU state during task switches.

use core::arch::asm;
use core::sync::atomic::Ordering;

use crate::drivers::apic::end_interrupt;
use crate::irq;
use crate::irq::PENDING_IRQS;
use crate::serial_print;
use crate::tasks::{SCHEDULER, task::TaskContext};

/// Pointer to where we should store the current RSP0 value for TSS updates
/// This is set by the GDT module to point to the TSS's RSP0 field
pub static mut TSS_RSP0_PTR: *mut u64 = core::ptr::null_mut();

/// Pure variable tracking the current task's kernel stack root for SYSCALL
#[unsafe(no_mangle)]
pub static mut CURRENT_KERNEL_STACK: u64 = 0;

/// Timer interrupt entry point - this is called from assembly
/// Saves current task state, potentially switches tasks, restores state
#[unsafe(no_mangle)]
pub extern "C" fn timer_tick(context_ptr: *mut TaskContext) {
    let context = unsafe { &mut *context_ptr };

    // Check if we came from user mode
    let from_usermode = (context.cs & 3) == 3;

    // Get scheduler
    let mut scheduler = SCHEDULER.lock();

    if !scheduler.is_initialized() {
        // Scheduler not ready yet, just print and return
        // This shouldn't happen, but just in case
        if from_usermode {
            serial_print!("u");
        } else {
            serial_print!(".");
        }

        drop(scheduler);
        end_interrupt();
        return;
    }

    // Print task ID
    if let Some(task_id) = scheduler.current_task_id() {
        serial_print!("{}", task_id);
    }

    // Try to schedule next task
    if let Some((old_ctx, new_ctx, new_kernel_stack)) = scheduler.schedule() {
        // Copy the current context to the old task
        unsafe {
            *old_ctx = *context;
        }

        // Load the new task's context
        unsafe {
            *context = *new_ctx;

            // Update TSS RSP0 to point to the new task's kernel stack
            CURRENT_KERNEL_STACK = new_kernel_stack;
            if !TSS_RSP0_PTR.is_null() {
                *TSS_RSP0_PTR = new_kernel_stack;
            }
        }
    }

    drop(scheduler); // prevent deadlock

    // Acknowledge interrupt
    end_interrupt();
}

/// The actual timer interrupt handler entry point
/// This is a naked function that saves all registers, calls timer_tick,
/// then restores registers and returns via iretq
#[unsafe(naked)]
pub extern "C" fn timer_interrupt_entry() {
    core::arch::naked_asm!(
        // At this point the CPU has pushed: SS, RSP, RFLAGS, CS, RIP
        // We need to save all general-purpose registers

        // Push all GP registers (in reverse order of TaskContext struct)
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
        // RSP now points to TaskContext on the stack
        // Pass it as argument to timer_tick
        "mov rdi, rsp",
        "call timer_tick",
        // Restore all GP registers (TaskContext may have been modified!)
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
        // Return from interrupt - CPU will pop RIP, CS, RFLAGS, RSP, SS
        "iretq",
    );
}

/// Switch to the first task (initial entry into user mode)
/// This sets up the context and jumps to user mode
///
/// TODO: Save FPU/MMX/SSE state if needed
#[unsafe(no_mangle)]
pub unsafe fn switch_to_first_task() -> ! {
    let scheduler = SCHEDULER.lock();

    let context = scheduler.current_context().expect("No tasks to run");
    let kernel_stack = scheduler
        .current_kernel_stack_top()
        .expect("No kernel stack");

    // Update TSS RSP0
    unsafe {
        CURRENT_KERNEL_STACK = kernel_stack;
        if !TSS_RSP0_PTR.is_null() {
            *TSS_RSP0_PTR = kernel_stack;
        }
    }

    // Load the context values
    let rip = context.rip;
    let cs = context.cs;
    let rflags = context.rflags;
    let rsp = context.rsp;
    let ss = context.ss;

    // Get user data selector for segment registers
    let user_data = ss;

    drop(scheduler);

    // Set up segments and iretq to user mode
    unsafe {
        asm!(
            // Set data segments to user data selector
            "mov ds, {ds:x}",
            "mov es, {ds:x}",
            "mov fs, {ds:x}",
            "mov gs, {ds:x}",

            // Push iretq frame
            "push {ss}",
            "push {rsp}",
            "push {rflags}",
            "push {cs}",
            "push {rip}",

            // Jump to user mode
            "iretq",

            ds = in(reg) user_data,
            ss = in(reg) ss,
            rsp = in(reg) rsp,
            rflags = in(reg) rflags,
            cs = in(reg) cs,
            rip = in(reg) rip,
            options(noreturn)
        );
    }
}

// ─── Generic IRQ entry ────────────────────────────────────────────────────────
//
// Each device gets a 2-instruction stub that stores its IRQ number and jumps
// to generic_irq_entry. The generic entry:
//   1. Saves the full TaskContext on the kernel stack (same layout as timer)
//   2. Calls irq_handler_c(context_ptr, irq_num)
//   3. Restores context (possibly a different task) and iretq
//
// This lets the kernel switch directly to a waiting driver task on the very
// same interrupt return path — no waiting for the next timer tick.

/// IRQ number being handled. Written by the per-device stub before the jump.
/// Safe because the CPU clears IF on interrupt delivery, so no other IRQ
/// can fire between the stub's write and generic_irq_entry reading it.
static mut CURRENT_IRQ_NUM: u8 = 0;

/// Shared IRQ entry — all driver interrupt stubs jump here.
#[unsafe(naked)]
pub extern "C" fn generic_irq_entry() {
    core::arch::naked_asm!(
        // Save all GP registers — same order as TaskContext (r15 at lowest addr)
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
        // rdi = *mut TaskContext (RSP points at saved r15)
        "mov rdi, rsp",
        // rsi = irq_num (zero-extended from the byte written by the stub)
        "movzx rsi, byte ptr [rip + {irq_num}]",
        "call {handler}",
        // Restore — context may now point to a different task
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

/// IRQ 1 (PS/2 Keyboard) — 2-instruction stub
#[unsafe(naked)]
pub extern "C" fn keyboard_irq_entry() {
    core::arch::naked_asm!(
        "mov byte ptr [rip + {irq_num}], 1",
        "jmp {generic}",
        irq_num = sym CURRENT_IRQ_NUM,
        generic = sym generic_irq_entry,
    );
}

/// IRQ 12 (PS/2 Mouse) — 2-instruction stub
#[unsafe(naked)]
pub extern "C" fn mouse_irq_entry() {
    core::arch::naked_asm!(
        "mov byte ptr [rip + {irq_num}], 12",
        "jmp {generic}",
        irq_num = sym CURRENT_IRQ_NUM,
        generic = sym generic_irq_entry,
    );
}

/// Called from generic_irq_entry with interrupts still off.
///
/// Wakes tasks sleeping on this IRQ and switches directly to the driver task
/// on the interrupt return path. The driver reads hardware data itself via
/// sys_port_in — the byte is still in the hardware register because nothing
/// has consumed it yet.
#[unsafe(no_mangle)]
pub extern "C" fn irq_handler_c(context_ptr: *mut TaskContext, irq_num: u64) {
    let context = unsafe { &mut *context_ptr };

    let mut scheduler = SCHEDULER.lock();

    // Wake tasks sleeping via sys_wait_irq(irq_num)
    let woke = scheduler.wake_irq(irq_num as u8);
    if !woke {
        // Nobody listening: leave a note
        PENDING_IRQS[irq_num as usize].store(true, Ordering::Relaxed);
    } else {
        // Did wake somebody, schedule
        // If a now-ready driver task is selected, switch to it immediately.
        if let Some((old_ctx, new_ctx, new_kernel_stack)) = scheduler.schedule() {
            unsafe {
                *old_ctx = *context;
                *context = *new_ctx;
                CURRENT_KERNEL_STACK = new_kernel_stack;
                if !TSS_RSP0_PTR.is_null() {
                    *TSS_RSP0_PTR = new_kernel_stack;
                }
            }
        }
    }

    drop(scheduler);
    end_interrupt();
}
