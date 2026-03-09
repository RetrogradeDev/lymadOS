// IRQ notification system
//
// Provides a lock-free mechanism for interrupt handlers to signal that an IRQ fired.
// The timer tick (which already holds the scheduler lock) drains pending IRQs
// and wakes any tasks waiting on them.
//
// This avoids the deadlock problem of trying to lock the scheduler from within
// an interrupt handler — since a keyboard IRQ can fire while timer_tick holds
// the scheduler lock.

use core::sync::atomic::{AtomicU64, Ordering};

use crate::tasks::scheduler::Scheduler;

/// Each bit represents a pending IRQ (0..63).
/// Interrupt handlers atomically set their bit; the timer tick atomically drains it.
static PENDING_IRQS: AtomicU64 = AtomicU64::new(0);

/// Called by interrupt handlers to signal that an IRQ fired.
/// This is lock-free and safe to call from any interrupt context.
pub fn notify_irq(irq: u8) {
    debug_assert!(irq < 64, "IRQ number must be < 64");
    PENDING_IRQS.fetch_or(1 << irq, Ordering::Release);
}

/// Called by the timer tick handler to drain all pending IRQs and wake tasks.
///
/// The caller must pass in a mutable reference to the scheduler (which it
/// already holds locked). This avoids a second lock acquisition.
pub fn drain_pending_irqs(scheduler: &mut Scheduler) {
    // Atomically grab and clear all pending bits
    let pending = PENDING_IRQS.swap(0, Ordering::AcqRel);

    if pending == 0 {
        return;
    }

    // Wake tasks for each pending IRQ
    let mut irq = 0u8;
    let mut bits = pending;
    while bits != 0 {
        if bits & 1 != 0 {
            scheduler.wake_tasks_irq(irq);
        }
        bits >>= 1;
        irq += 1;
    }
}
