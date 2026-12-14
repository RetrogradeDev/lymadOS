// IRQ doorbell

use core::sync::atomic::AtomicBool;

/// Pending-IRQ bitfield for the timer-tick fallback path
pub static PENDING_IRQS: [AtomicBool; 16] = [const { AtomicBool::new(false) }; 16];
