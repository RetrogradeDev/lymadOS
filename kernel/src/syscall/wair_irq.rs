// Sleep the current task until an IRQ occurs
// TODO: Check wether the process has the right permissions to sleep on this IRQ

use core::arch::asm;
use core::sync::atomic::Ordering;

use crate::interrupts::RESCHEDULE_VECTOR;
use crate::irq::PENDING_IRQS;
use crate::tasks::scheduler::with_scheduler;

pub fn syscall_entry(irq: u8) -> u64 {
    if irq >= 16 {
        panic!("Bad irq");
    }

    with_scheduler(|scheduler| {
        let must_sleep = if PENDING_IRQS[irq as usize].swap(false, Ordering::AcqRel) {
            false
        } else {
            scheduler.sleep_current_task_irq(irq);
            true
        };

        if must_sleep {
            // Enter the scheduler from Ring 0. The interrupt handler saves the
            // current syscall stack frame and switches to another task. When this
            // task is made Ready and selected again, execution resumes after INT.
            unsafe {
                asm!("int {vector}", vector = const RESCHEDULE_VECTOR);
            }
        }
    });

    0
}
