// Sleep the current task until an IRQ occurs
// TODO: Check wether the process has the right permissions to sleep on this IRQ

use core::sync::atomic::Ordering;

use crate::irq::PENDING_IRQS;
use crate::serial_println;
use crate::tasks::scheduler::with_scheduler;
use crate::tasks::task::TaskState;

pub fn syscall_entry(irq: u8) -> u64 {
    if irq >= 16 {
        panic!("Bad irq");
    }

    let (must_sleep, task_id) = with_scheduler(|scheduler| {
        if PENDING_IRQS[irq as usize].swap(false, Ordering::Relaxed) {
            (false, 0)
        } else {
            scheduler.sleep_current_task_irq(irq); // also sets waiting_irq
            (true, scheduler.current_task_id().unwrap())
        }
    });

    if must_sleep {
        serial_println!("Task {} is sleeping on IRQ {}", task_id, irq);

        // We are now marked Sleeping.
        // We loop and halt the CPU until our state is restored to Ready
        // by the IRQ handler in 'switch.rs'.
        //
        // The syscall runs on the task's dedicated kernel stack,
        // so it is safe to context-switch away from inside this loop.
        loop {
            let is_ready = with_scheduler(|scheduler| {
                let task = scheduler.get_task_by_id(task_id).unwrap();
                task.state == TaskState::Ready
            });

            if is_ready {
                break;
            }

            // Enable interrupts and wait for the next interrupt
            // Use an explicit `int 32` to immediately yield the CPU
            // to the idle task or other ready tasks.
            unsafe {
                core::arch::asm!("sti; int 32"); // trigger immediate reschedule
            }
        }
    }

    0
}
