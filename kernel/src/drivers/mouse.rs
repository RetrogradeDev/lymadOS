// Mouse driver
//
// The interrupt entry point (mouse_irq_entry) lives in tasks/switch.rs so
// it can save the full TaskContext and switch directly to the driver task on
// the interrupt return path, without waiting for the next timer tick.
//
// Raw PS/2 data bytes are buffered by irq::handle_irq(12) inside the ISR and
// exposed to userspace drivers via the sys_read_irq_data(12) syscall.

use ps2_mouse::Mouse;

static mut MOUSE: Mouse = Mouse::new();

/// Send PS/2 initialization commands to enable the mouse.
/// After this, data bytes arrive via IRQ 12 (mouse_irq_entry) and are
/// stored in the irq module's per-IRQ buffer for userspace consumption.
pub fn init_mouse() {
    unsafe {
        #[allow(static_mut_refs)]
        MOUSE.init().unwrap();
    }
}
