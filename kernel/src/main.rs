#![no_std]
#![no_main]

extern crate alloc;

use alloc::{boxed::Box, rc::Rc, vec, vec::Vec};

#[cfg(not(test))]
use core::panic::PanicInfo;

use bootloader_api::{BootInfo, BootloaderConfig, config::Mapping, entry_point};

use kernel::{
    mm::{allocator, memory::BootInfoFrameAllocator, mmio::MMIO_SLOT, user::BuddyFrameAllocator},
    serial_println,
    tasks::{scheduler::with_scheduler, switch::switch_to_first_task, task::Task},
};
use x86_64::VirtAddr;
use x86_64::instructions::interrupts;

// PML4 entry 510
const KERNEL_BASE: u64 = 0xFFFF_FF00_0000_0000;
// Reserve PML4 entry 511 for MMIO.
const MMIO_WINDOW_START: u64 = ((MMIO_SLOT as u64) << 39) | 0xFFFF_0000_0000_0000;

// Keep all dynamically allocated bootloader mappings in the upper half
const DYNAMIC_RANGE_START: u64 = 0xFFFF_8000_0000_0000;
const DYNAMIC_RANGE_END: u64 = MMIO_WINDOW_START - 0x1000;

static BOOTLOADER_CONFIG: BootloaderConfig = {
    let mut config = BootloaderConfig::new_default();

    // Load the kernel image in higher-half address
    config.mappings.kernel_base = Mapping::FixedAddress(KERNEL_BASE);

    // Keep the bootloaders dynamic mappings in the upper half
    config.mappings.dynamic_range_start = Some(DYNAMIC_RANGE_START);
    config.mappings.dynamic_range_end = Some(DYNAMIC_RANGE_END);

    config.mappings.physical_memory = Some(Mapping::Dynamic);

    config
};

entry_point!(main, config = &BOOTLOADER_CONFIG);

fn main(boot_info: &'static mut BootInfo) -> ! {
    kernel::init(); // If you dare to call serial_print before this, I'm not responsible for the consequences...

    serial_println!("Hello World!");

    serial_println!(
        "Kernel addr: {:x}\nKernel len: {:x}\nimg offset: {:x}\nmem offset: {:x}\nstack bottem: {:x}\nkernel: {:x}",
        boot_info.kernel_addr,
        boot_info.kernel_len,
        boot_info.kernel_image_offset,
        boot_info.physical_memory_offset.into_option().unwrap(),
        boot_info.kernel_stack_bottom,
        main as *const () as u64
    );

    let phys_mem_offset = VirtAddr::new(boot_info.physical_memory_offset.into_option().unwrap());
    let mut mapper = unsafe { kernel::mm::memory::init(phys_mem_offset) };
    let frame_allocator = unsafe { BootInfoFrameAllocator::init(&boot_info.memory_regions) };

    serial_println!("Initializing graphics...");

    // let mut framebuffer = Framebuffer::new(
    //     boot_info.framebuffer.take().unwrap(),
    //     &mut frame_allocator,
    //     phys_mem_offset.as_u64(),
    // );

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

    // test_framebuffer(&mut framebuffer);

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

    unsafe { kernel::mm::address_space::init(phys_mem_offset) };
    kernel::mm::mmio::init().expect("Failed to init mmio");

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

    let mut buddy_frame_alloc = BuddyFrameAllocator;

    serial_println!("Creating keyboard driver task...");

    static KEYBOARD_DRIVER_ELF: &[u8] = include_bytes!("resources/keyboard_driver.elf");
    serial_println!(
        "Embedded keyboard_driver.elf: {} bytes",
        KEYBOARD_DRIVER_ELF.len()
    );

    let keyboard_driver_task = match unsafe {
        Task::from_elf(KEYBOARD_DRIVER_ELF, &mut buddy_frame_alloc, phys_mem_offset)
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
        keyboard_driver_task.entry_point
    );

    static HELLO_DRIVER_ELF: &[u8] = include_bytes!("resources/hello_world.elf");
    serial_println!("Embedded hello_world.elf: {} bytes", HELLO_DRIVER_ELF.len());

    let hello_driver_task = match unsafe {
        Task::from_elf(HELLO_DRIVER_ELF, &mut buddy_frame_alloc, phys_mem_offset)
    } {
        Ok(task) => task,
        Err(e) => {
            serial_println!("Failed to load hello driver ELF: {:?}", e);
            panic!("Hello driver ELF loading failed");
        }
    };

    serial_println!(
        "Hello Driver Task {} created (entry=0x{:x})",
        hello_driver_task.id,
        hello_driver_task.entry_point
    );

    // Do not allow the timer to preempt the boot thread after the scheduler
    // marks the first task Running but before switch_to_first_task installs
    // that task's initial saved_rsp. The first task enters with IF=1 in its
    // initial RFLAGS value.
    interrupts::disable();

    with_scheduler(|scheduler| {
        scheduler.add_task(keyboard_driver_task);
        scheduler.add_task(hello_driver_task);

        serial_println!("Total tasks: {}", scheduler.task_count());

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
