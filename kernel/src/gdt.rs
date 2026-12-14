use core::cell::UnsafeCell;
use x86_64::{
    VirtAddr,
    structures::{
        gdt::{Descriptor, GlobalDescriptorTable, SegmentSelector},
        tss::TaskStateSegment,
    },
};

use spin::Lazy;

const STACK_SIZE: usize = 4096 * 5;

pub const DOUBLE_FAULT_IST_INDEX: u16 = 0;
pub const PAGE_FAULT_IST_INDEX: u16 = 1;
pub const GENERAL_PROTECTION_FAULT_IST_INDEX: u16 = 2;

/// The TSS must live at a stable address because the GDT descriptor stores
/// its address. UnsafeCell permits updating RSP0 after the TSS descriptor has
/// been installed. This kernel currently runs on one CPU; callers update
/// RSP0 with maskable interrupts disabled.
pub struct TssCell(UnsafeCell<TaskStateSegment>);

// SAFETY: this kernel is currently single-CPU. TSS writes are serialized by
// disabling maskable interrupts, and the CPU itself reads the TSS on entry.
unsafe impl Sync for TssCell {}

impl TssCell {
    fn new(tss: TaskStateSegment) -> Self {
        Self(UnsafeCell::new(tss))
    }

    fn get(&self) -> &TaskStateSegment {
        // SAFETY: TSS is stored in a static Lazy and is never moved after init.
        unsafe { &*self.0.get() }
    }

    fn set_rsp0(&self, stack_top: u64) {
        // SAFETY: see the single-CPU/interrupt-disabled invariant above.
        unsafe {
            let rsp0 = core::ptr::addr_of_mut!((*self.0.get()).privilege_stack_table[0]);
            rsp0.write_unaligned(VirtAddr::new(stack_top));
        }
    }
}

#[repr(C, align(16))]
struct InterruptStack([u8; STACK_SIZE]);

pub static TSS: Lazy<TssCell> = Lazy::new(|| {
    let mut tss = TaskStateSegment::new();

    tss.interrupt_stack_table[DOUBLE_FAULT_IST_INDEX as usize] = {
        static mut STACK: InterruptStack = InterruptStack([0; STACK_SIZE]);
        let stack_start = VirtAddr::from_ptr(&raw const STACK);
        stack_start + STACK_SIZE as u64
    };

    tss.interrupt_stack_table[PAGE_FAULT_IST_INDEX as usize] = {
        static mut STACK: InterruptStack = InterruptStack([0; STACK_SIZE]);
        let stack_start = VirtAddr::from_ptr(&raw const STACK);
        stack_start + STACK_SIZE as u64
    };

    tss.interrupt_stack_table[GENERAL_PROTECTION_FAULT_IST_INDEX as usize] = {
        static mut STACK: InterruptStack = InterruptStack([0; STACK_SIZE]);
        let stack_start = VirtAddr::from_ptr(&raw const STACK);
        stack_start + STACK_SIZE as u64
    };

    // Fallback stack used until the scheduler selects its first task.
    tss.privilege_stack_table[0] = {
        static mut KERNEL_STACK: InterruptStack = InterruptStack([0; STACK_SIZE]);
        let stack_start = VirtAddr::from_ptr(&raw const KERNEL_STACK);
        stack_start + STACK_SIZE as u64
    };

    TssCell::new(tss)
});

pub struct Selectors {
    pub code: SegmentSelector,
    pub data: SegmentSelector,
    pub user_code: SegmentSelector,
    pub user_data: SegmentSelector,
    pub tss: SegmentSelector,
}

pub static GDT: Lazy<(GlobalDescriptorTable, Selectors)> = Lazy::new(|| {
    let mut gdt = GlobalDescriptorTable::new();

    let code = gdt.append(Descriptor::kernel_code_segment());
    let data = gdt.append(Descriptor::kernel_data_segment());

    let user_data = gdt.append(Descriptor::user_data_segment());
    let user_code = gdt.append(Descriptor::user_code_segment());

    // TSS lives inside a static TssCell, so this reference remains valid for
    // the lifetime of the GDT descriptor.
    let tss = gdt.append(Descriptor::tss_segment(TssCell::get(&*TSS)));

    (
        gdt,
        Selectors {
            code,
            data,
            user_code,
            user_data,
            tss,
        },
    )
});

/// Update the kernel stack used by hardware when an interrupt transitions
/// from Ring 3 to Ring 0. Call with maskable interrupts disabled.
pub fn set_rsp0(stack_top: u64) {
    TssCell::set_rsp0(&*TSS, stack_top);
}

pub fn init() {
    use x86_64::instructions::segmentation::{CS, DS, SS, Segment};
    use x86_64::instructions::tables::load_tss;

    GDT.0.load();

    unsafe {
        CS::set_reg(GDT.1.code);
        SS::set_reg(GDT.1.data);
        DS::set_reg(GDT.1.data);
        load_tss(GDT.1.tss);
    }
}

/// Returns the virtual address of TSS.RSP0 for debugging.
pub fn rsp0_field_address() -> u64 {
    let tss_cell = &*TSS;

    unsafe {
        let tss_ptr = tss_cell.0.get();

        core::ptr::addr_of!((*tss_ptr).privilege_stack_table[0]) as u64
    }
}
