// IRQ notification system
//
// notify_irq / drain_pending_irqs: lock-free fallback used by the timer tick
// for IRQs that don't have a dedicated naked-function entry point yet.
//
// For IRQs that do have a dedicated entry (keyboard, mouse — see
// tasks/switch.rs), the driver simply calls sys_port_in to read the hardware
// data port directly after being woken. No kernel-side buffer is needed
// because the PS/2 controller holds the byte until the port is read, and
// the driver task runs on the interrupt return path before anything else can
// consume it.

use crate::serial_println;
use core::sync::atomic::{AtomicU64, Ordering};

use crate::tasks::scheduler::Scheduler;

/// Pending-IRQ bitfield for the timer-tick fallback path.
/// Each bit represents one IRQ number (0..63).
static PENDING_IRQS: AtomicU64 = AtomicU64::new(0);

/// Signal an IRQ from an interrupt handler without taking any locks.
/// Safe to call from any interrupt context.
pub fn notify_irq(irq: u8) {
    debug_assert!(irq < 64, "IRQ number must be < 64");
    PENDING_IRQS.fetch_or(1 << irq, Ordering::Release);

    serial_println!("IRQ {} notified", irq);
}

/// Drain all pending IRQs and wake waiting tasks.
/// Must be called with the scheduler already locked (timer_tick holds it).
pub fn drain_pending_irqs(scheduler: &mut Scheduler) {
    let pending = PENDING_IRQS.swap(0, Ordering::AcqRel);

    if pending == 0 {
        return;
    }

    let mut irq = 0u8;
    let mut bits = pending;
    while bits != 0 {
        if bits & 1 != 0 {
            serial_println!("Draining IRQ {}", irq);

            scheduler.wake_tasks_irq(irq);
        }
        bits >>= 1;
        irq += 1;
    }
}
