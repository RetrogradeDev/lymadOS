// Keyboard driver
//
// The interrupt entry point (keyboard_irq_entry) lives in tasks/switch.rs so
// it can save the full TaskContext and switch directly to the driver task on
// the interrupt return path, without waiting for the next timer tick.
//
// Raw PS/2 scancodes are buffered by irq::handle_irq(1) inside the ISR and
// exposed to userspace drivers via the sys_read_irq_data(1) syscall.
