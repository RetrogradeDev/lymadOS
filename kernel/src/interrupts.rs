use x86_64::structures::idt::{InterruptDescriptorTable, InterruptStackFrame, PageFaultErrorCode};

use crate::tasks::switch::{timer_interrupt_entry, yield_interrupt_entry};
use crate::{
    drivers::exit::{QemuExitCode, exit_qemu},
    gdt, serial_println,
};

use spin::Lazy;

#[derive(Debug, Clone, Copy)]
#[repr(u8)]
pub enum InterruptIndex {
    Keyboard = 33,
    Timer = 32,
    Mouse = 44,
}

/// Dedicated Ring-0 software interrupt used to yield the current task.
pub const RESCHEDULE_VECTOR: u8 = 0x81;

pub static IDT: Lazy<InterruptDescriptorTable> = Lazy::new(|| {
    let mut idt = InterruptDescriptorTable::new();

    unsafe {
        idt.double_fault
            .set_handler_fn(double_fault_handler)
            .set_stack_index(gdt::DOUBLE_FAULT_IST_INDEX);

        idt.general_protection_fault
            .set_handler_fn(general_protection_fault_handler)
            .set_stack_index(gdt::GENERAL_PROTECTION_FAULT_IST_INDEX);

        idt.page_fault
            .set_handler_fn(page_fault_handler)
            .set_stack_index(gdt::PAGE_FAULT_IST_INDEX);
    }

    idt.divide_error.set_handler_fn(divide_by_zero_handler);

    // We cast to the expected type since it's a naked function that manages its own frame
    unsafe {
        let handler: extern "x86-interrupt" fn(InterruptStackFrame) =
            core::mem::transmute(timer_interrupt_entry as *const ());
        idt[InterruptIndex::Timer as u8].set_handler_fn(handler);
    }

    // Software reschedule interrupt. It is intentionally separate from the
    // LAPIC timer vector so it does not send an APIC EOI.
    unsafe {
        let handler: extern "x86-interrupt" fn(InterruptStackFrame) =
            core::mem::transmute(yield_interrupt_entry as *const ());
        idt[RESCHEDULE_VECTOR].set_handler_fn(handler);
    }

    // keyboard_irq_entry and mouse_irq_entry are naked functions, so we use
    // the same transmute trick as the timer handler.
    unsafe {
        let handler: extern "x86-interrupt" fn(InterruptStackFrame) =
            core::mem::transmute(crate::tasks::switch::keyboard_irq_entry as *const ());
        idt[InterruptIndex::Keyboard as u8].set_handler_fn(handler);

        let handler: extern "x86-interrupt" fn(InterruptStackFrame) =
            core::mem::transmute(crate::tasks::switch::mouse_irq_entry as *const ());
        idt[InterruptIndex::Mouse as u8].set_handler_fn(handler);
    }

    idt
});

pub fn init() {
    IDT.load();
}

extern "x86-interrupt" fn divide_by_zero_handler(stack_frame: InterruptStackFrame) {
    serial_println!("EXCEPTION: DIVIDE BY ZERO\n{:#?}", stack_frame);

    exit_qemu(QemuExitCode::Failed)
}

extern "x86-interrupt" fn double_fault_handler(
    stack_frame: InterruptStackFrame,
    _error_code: u64,
) -> ! {
    serial_println!("EXCEPTION: DOUBLE FAULT\n{:#?}", stack_frame);

    exit_qemu(QemuExitCode::Failed)
}

extern "x86-interrupt" fn page_fault_handler(
    stack_frame: InterruptStackFrame,
    error_code: PageFaultErrorCode,
) {
    use x86_64::registers::control::Cr2;

    serial_println!("EXCEPTION: PAGE FAULT");
    serial_println!("Accessed Address: {:?}", Cr2::read());
    serial_println!("Error Code: {:?}", error_code);
    serial_println!("{:#?}", stack_frame);

    unsafe {
        crate::serial_println!(
            "DEBUG_RESTORED_RSP = {:#x}",
            core::ptr::read_volatile(core::ptr::addr_of!(
                crate::tasks::switch::DEBUG_RESTORED_RSP
            ))
        );

        crate::serial_println!(
            "DEBUG_IDLE_ENTRY_RSP = {:#x}",
            core::ptr::read_volatile(core::ptr::addr_of!(
                crate::tasks::switch::DEBUG_IDLE_ENTRY_RSP
            ))
        );
    }

    exit_qemu(QemuExitCode::Failed)
}

extern "x86-interrupt" fn general_protection_fault_handler(
    stack_frame: InterruptStackFrame,
    error_code: u64,
) {
    serial_println!("EXCEPTION: GENERAL PROTECTION FAULT");
    serial_println!("Error Code: {:?}", error_code);
    serial_println!("{:#?}", stack_frame);

    exit_qemu(QemuExitCode::Failed)
}
