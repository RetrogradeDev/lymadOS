//! Per-process address spaces.
//!
//! # Layout
//!
//! The top-level page table (PML4) has 512 slots, each covering 512 GiB
//! Every address space splits them into two groups:
//!
//!   slots in USER_SLOTS        all other slots
//!   -------------------        ---------------
//!   private to the process     copied from the *master* PML4 when the
//!   start empty; the ELF       address space is created, so the kernel
//!   loader fills them; they    (code, heap, stacks, physical-memory map,
//!   are freed on drop          MMIO window) is mapped identically in every
//!                              address space
//!
//! Copying a PML4 slot copies a pointer to a lower-level table, so any
//! change made below that level (new P2/P1 tables, new leaf pages) is
//! visible in every address space automatically. Only a slot that was
//! empty when an address space was created can go stale. Two defences:
//!
//!  1. reserve_kernel_slot creates the (empty) P3 table of a slot up
//!     front, before the first process exists.
//!  2. sync_kernel_slot repairs a missed slot lazily from the kernel-mode
//!     page-fault handler.
//!
//! # IMPORTANT
//!
//! Dropping an AddressSpace frees memory, so it must happen in thread
//! context, never inside an ISR, and NEVER WHILE IT'S LOADED IN CR3!!!

use core::ops::Range;
use core::sync::atomic::{AtomicU64, Ordering};

use x86_64::{
    PhysAddr, VirtAddr,
    registers::control::Cr3,
    structures::paging::{
        OffsetPageTable, PageTable, PageTableFlags, PhysFrame, page_table::PageTableEntry,
    },
};

use crate::mm::allocator;

/// PML4 slots that belong to userspace.
pub const USER_SLOTS: Range<usize> = 0..256;

/// First address that is NOT user space
pub const USER_SPACE_LIMIT: u64 = (USER_SLOTS.end as u64) << 39;

const FRAME_SIZE: usize = 4096;

// TODO: is this needed?
/// Virtual address at which all physical memory is mapped
static PHYS_OFFSET: AtomicU64 = AtomicU64::new(0);
/// Physical address of the master PML4
static MASTER_ROOT: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressSpaceError {
    /// frame allocator is out of memory
    OutOfMemory,
    /// PML4 slot is already used by something else
    SlotInUse,
}

/// The PML4 currently loaded in CR3
pub fn loaded_root() -> PhysFrame {
    Cr3::read().0
}

/// Load a PML4 into CR3
pub unsafe fn load_root(frame: PhysFrame) {
    // Keep the PWT/PCD cache-control bits that are already in CR3
    let (_, flags) = Cr3::read();
    unsafe { Cr3::write(frame, flags) };
}

/// Record the physical-memory offset and adopt the PML4 that is loaded right
/// now as the master
///
/// # Safety
/// phys_offset must be the offset at which the bootloader mapped all
/// physical memory, and the loaded PML4 must contain every kernel mapping
pub unsafe fn init(phys_offset: VirtAddr) {
    unsafe { init_with(phys_offset, loaded_root()) }
}

/// Like init(), with an explicit master PML4
pub unsafe fn init_with(phys_offset: VirtAddr, master: PhysFrame) {
    PHYS_OFFSET.store(phys_offset.as_u64(), Ordering::Relaxed);
    MASTER_ROOT.store(master.start_address().as_u64(), Ordering::Relaxed);
}

/// The master PML4: the root of the kernel-only address space. Kernel tasks run on this
pub fn kernel_root() -> PhysFrame {
    PhysFrame::containing_address(PhysAddr::new(MASTER_ROOT.load(Ordering::Relaxed)))
}

/// Pointer to a frame's contents through the kernel's physical memory map
fn frame_ptr(frame: PhysFrame) -> *mut u8 {
    (PHYS_OFFSET.load(Ordering::Relaxed) + frame.start_address().as_u64()) as *mut u8
}

fn table_ptr(frame: PhysFrame) -> *mut PageTable {
    frame_ptr(frame) as *mut PageTable
}

/// Pointer to one entry of a page table, without ever forming a reference to the whole table
fn entry_ptr(table: *mut PageTable, slot: usize) -> *mut PageTableEntry {
    debug_assert!(slot < 512);
    unsafe { (table as *mut PageTableEntry).add(slot) }
}

/// Zero a frame and give it back to the buddy allocator
fn release_frame(frame: PhysFrame) {
    // SAFETY: the caller is giving the frame up, so nothing else uses it
    unsafe { core::ptr::write_bytes(frame_ptr(frame), 0, FRAME_SIZE) };
    allocator::deallocate_frame(frame); // TODO
}

/// A process's page tables. Owns the PML4 and everything below its USER_SLOTS
pub struct AddressSpace {
    root: PhysFrame,
}

impl AddressSpace {
    /// Create an address space with an empty user half and the kernel half copied
    pub fn new() -> Result<Self, AddressSpaceError> {
        let root = allocator::allocate_frame().ok_or(AddressSpaceError::OutOfMemory)?;
        let new = table_ptr(root);
        let master = table_ptr(kernel_root());

        unsafe {
            (&mut *new).zero();
            for slot in 0..512 {
                if !USER_SLOTS.contains(&slot) {
                    core::ptr::write(
                        entry_ptr(new, slot),
                        core::ptr::read(entry_ptr(master, slot)),
                    );
                }
            }
        }

        Ok(Self { root })
    }

    /// PML4 frame
    pub fn root(&self) -> PhysFrame {
        self.root
    }

    /// a mapper for building this address space
    pub fn mapper(&mut self) -> OffsetPageTable<'_> {
        let offset = VirtAddr::new(PHYS_OFFSET.load(Ordering::Relaxed));
        unsafe { OffsetPageTable::new(&mut *table_ptr(self.root), offset) }
    }

    /// check whether this address space is the one loaded in CR3
    pub fn is_active(&self) -> bool {
        loaded_root() == self.root
    }
}

impl Drop for AddressSpace {
    fn drop(&mut self) {
        // freeing the tables the CPU is walking would be catastrophic
        assert!(
            !self.is_active(),
            "dropping the address space that is loaded in CR3"
        );

        // SAFETY: we own the user half exclusively and it is not loaded.
        unsafe { free_user_half(self.root) };
        release_frame(self.root);
    }
}

/// Make root the active address space.
///
/// # Safety
/// root must be a PML4 that maps the currently running kernel code and stack
pub unsafe fn switch_to(root: PhysFrame) {
    // avoid useless TLB flush
    if loaded_root() != root {
        unsafe { load_root(root) };
    }
}

/// Free every page and page table reachable from the user slots of root.
/// The PML4 frame itself is left to the caller.
unsafe fn free_user_half(root: PhysFrame) {
    let pml4 = unsafe { &mut *table_ptr(root) };

    for slot in USER_SLOTS {
        let entry = &mut pml4[slot];
        if entry.flags().contains(PageTableFlags::PRESENT) {
            let p3 = PhysFrame::containing_address(entry.addr());
            unsafe { free_subtree(p3, 3) };
            entry.set_unused();
        }
    }
}

/// Free the page table in "frame and everything below it.
unsafe fn free_subtree(frame: PhysFrame, level: u8) {
    // SAFETY: the table belongs to the address space being destroyed.
    let table = unsafe { &mut *table_ptr(frame) };

    for entry in table.iter_mut() {
        let flags = entry.flags();
        if !flags.contains(PageTableFlags::PRESENT) {
            continue;
        }

        let child = PhysFrame::containing_address(entry.addr());
        if level == 1 {
            // A 4 KiB data page owned by the process. With shared memory this
            // is the one place that will need a reference count.
            release_frame(child);
        } else {
            assert!(
                !flags.contains(PageTableFlags::HUGE_PAGE),
                "huge pages are not supported in the user half"
            );
            unsafe { free_subtree(child, level - 1) };
        }
        entry.set_unused();
    }

    release_frame(frame);
}

/// Give a kernel PML4 slot its own empty next-level table in the master PML4 (like for MMIO)
pub fn reserve_kernel_slot(slot: usize) -> Result<(), AddressSpaceError> {
    assert!(slot < 512 && !USER_SLOTS.contains(&slot));

    // SAFETY: the master table is only touched from kernel setup code
    let master = unsafe { &mut *table_ptr(kernel_root()) };
    if !master[slot].is_unused() {
        return Err(AddressSpaceError::SlotInUse);
    }

    let frame = allocator::allocate_frame().ok_or(AddressSpaceError::OutOfMemory)?;
    // SAFETY: fresh frame, only we know about it
    unsafe { (&mut *table_ptr(frame)).zero() };

    // Kernel tables must NOT be USER_ACCESSIBLE
    master[slot].set_addr(
        frame.start_address(),
        PageTableFlags::PRESENT | PageTableFlags::WRITABLE,
    );
    Ok(())
}

/// Safety net for a kernel slot that was filled after the loaded address
/// space was created. Should be called from the page-fault handler for faults taken
/// in kernel mode
pub fn sync_kernel_slot(addr: VirtAddr) -> bool {
    let slot = usize::from(addr.p4_index());
    if USER_SLOTS.contains(&slot) {
        return false;
    }

    let master = table_ptr(kernel_root());
    let current = table_ptr(loaded_root());

    let (from, to) = (entry_ptr(master, slot), entry_ptr(current, slot));

    // SAFETY: both pointers are valid PML4 entries
    unsafe {
        if (&*from).is_unused() || !(&*to).is_unused() {
            return false;
        }
        core::ptr::write(to, core::ptr::read(from));
    }
    true
}
