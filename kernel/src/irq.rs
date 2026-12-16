use core::sync::atomic::AtomicBool;

/// Pending-IRQ bitfield
pub static PENDING_IRQS: [AtomicBool; 16] = [const { AtomicBool::new(false) }; 16];
