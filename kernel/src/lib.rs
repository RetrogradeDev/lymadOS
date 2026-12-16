#![no_std]
#![feature(abi_x86_interrupt)]
#![feature(atomic_ptr_null)]

extern crate alloc;

use x86_64::instructions::hlt;

pub mod drivers;
pub mod framebuffer;
pub mod gdt;
pub mod graphics;
pub mod interrupts;
pub mod irq;
pub mod mm;
pub mod syscall;
pub mod tasks;

/// Initialize the kernel
pub fn init() {
    drivers::init();

    gdt::init();
    interrupts::init();

    tasks::init();
}

/// Halt the CPU forever
pub fn hlt_loop() -> ! {
    loop {
        hlt();
    }
}
