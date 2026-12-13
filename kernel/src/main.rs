#![no_std]
#![no_main]

extern crate alloc;

use alloc::{boxed::Box, rc::Rc, vec, vec::Vec};

#[cfg(not(test))]
use core::panic::PanicInfo;

use bootloader_api::{BootInfo, BootloaderConfig, config::Mapping, entry_point};

use kernel::{
    framebuffer::Framebuffer,
    graphics::test_framebuffer,
    mm::{allocator, memory::BootInfoFrameAllocator, user::BuddyFrameAllocator},
    serial_println,
    tasks::{SCHEDULER, scheduler::with_scheduler, switch::switch_to_first_task, task::Task},
};
use x86_64::VirtAddr;
use x86_64::instructions::interrupts;

static BOOTLOADER_CONFIG: BootloaderConfig = {
    let mut config = BootloaderConfig::new_default();
    config.mappings.physical_memory = Some(Mapping::Dynamic);
    config
};

entry_point!(main, config = &BOOTLOADER_CONFIG);

fn main(boot_info: &'static mut BootInfo) -> ! {
    kernel::init(); // If you dare to call serial_print before this, I'm not responsible for the consequences...

    serial_println!("Hello World!");

    let phys_mem_offset = VirtAddr::new(boot_info.physical_memory_offset.into_option().unwrap());
    let mut mapper = unsafe { kernel::mm::memory::init(phys_mem_offset) };
    let mut frame_allocator = unsafe { BootInfoFrameAllocator::init(&boot_info.memory_regions) };

    serial_println!("Initializing graphics...");

    let mut framebuffer = Framebuffer::new(
        boot_info.framebuffer.take().unwrap(),
        &mut frame_allocator,
        phys_mem_offset.as_u64(),
    );

    // serial_println!("Testing graphics...");

    // for ticks in 0..100 {
    //     intro(&mut framebuffer, ticks);
    // }

    // // Wait for a bit
    // for _ in 0..250_000 {
    //     // just burn some time
    //     interrupts::without_interrupts(|| {});
    // }

    // for ticks in (0..50).rev() {
    //     intro(&mut framebuffer, ticks * 2);
    // }

    // serial_println!("Done");

    test_framebuffer(&mut framebuffer);

    serial_println!("Initializing heap...");

    allocator::init_heap(phys_mem_offset.as_u64() as usize);

    // Just grab all frames and add them to the buddy system for testing
    let mut frame_iter = frame_allocator.usable_frames();
    for frame in frame_iter.by_ref() {
        let phys_addr = frame.start_address();
        let virt_addr = phys_mem_offset + phys_addr.as_u64();

        unsafe { allocator::add_frame(virt_addr.as_mut_ptr()) };
    }

    // drop the iterator to make us able to borrow frame_allocator again later
    drop(frame_iter);

    // allocate a number on the heap
    let heap_value = Box::new(41);
    serial_println!("heap_value at {:p}", heap_value);

    // create a dynamically sized vector
    let mut vec = Vec::new();
    for i in 0..500 {
        vec.push(i);
    }
    serial_println!("vec at {:p}", vec.as_slice());

    // create a reference counted vector -> will be freed when count reaches 0
    let reference_counted = Rc::new(vec![1, 2, 3]);
    let cloned_reference = reference_counted.clone();
    serial_println!(
        "current reference count is {}",
        Rc::strong_count(&cloned_reference)
    );
    core::mem::drop(reference_counted);
    serial_println!(
        "reference count is {} now",
        Rc::strong_count(&cloned_reference)
    );

    serial_println!("Initializing APIC...");
    unsafe {
        kernel::drivers::apic::init(
            *boot_info.rsdp_addr.as_ref().unwrap() as usize,
            phys_mem_offset,
            &mut mapper,
            &mut BuddyFrameAllocator,
        );
    };

    interrupts::enable();

    serial_println!("Creating keyboard driver task...");

    static KEYBOARD_DRIVER_ELF: &[u8] = include_bytes!("resources/keyboard_driver.elf");
    serial_println!(
        "Embedded keyboard_driver.elf: {} bytes",
        KEYBOARD_DRIVER_ELF.len()
    );

    let mut buddy_frame_alloc = BuddyFrameAllocator;

    let keyboard_driver_task = match unsafe {
        Task::from_elf(
            KEYBOARD_DRIVER_ELF,
            &mut mapper,
            &mut buddy_frame_alloc,
            phys_mem_offset,
        )
    } {
        Ok(task) => task,
        Err(e) => {
            serial_println!("Failed to load keyboard driver ELF: {:?}", e);
            panic!("Keyboard driver ELF loading failed");
        }
    };

    serial_println!(
        "Keyboard Driver Task {} created (entry=0x{:x})",
        keyboard_driver_task.id,
        keyboard_driver_task.context.rip
    );

    with_scheduler(|scheduler| {
        scheduler.add_task(keyboard_driver_task);

        serial_println!("Total tasks: {}", scheduler.task_count());

        // We should only enable interrupts AFTER the task is created,
        // to avoid accidentally context-switching from the timer tick
        // before we initialize our switch_to_first_task stub!
        // But since we already enabled them above, let's disable them before starting
        // x86_64::instructions::interrupts::disable();

        // Start the scheduler
        scheduler.start();
    });

    serial_println!("Switching to first task...");

    // Switch to the first task (never returns)
    unsafe {
        switch_to_first_task();
    }
}

#[cfg(not(test))]
#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    serial_println!("[failed]\n");
    serial_println!("Error: {}\n", info);

    kernel::drivers::exit::exit_qemu(kernel::drivers::exit::QemuExitCode::Failed);
}
