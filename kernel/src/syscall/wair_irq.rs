// Sleep the current task until an IRQ occurs
// TODO: Check wether the process has the right permissions to sleep on this IRQ

use crate::tasks::SCHEDULER;

pub fn syscall_entry(irq: u8) -> u64 {
    let mut scheduler = SCHEDULER.lock();
    scheduler.sleep_current_task_irq(irq);
    // The task is now marked Sleeping. When we return to userspace, the next
    // timer interrupt will see the task is sleeping and skip it. When the IRQ
    // fires, the handler calls irq::notify_irq(N), the timer tick drains it
    // and wakes this task, and it gets scheduled again.
    0
}
