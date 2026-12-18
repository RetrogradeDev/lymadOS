//! Kernel MMIO window
//!
//! Device registers are mapped here instead of at identity addresses such as 0xFEE0_0000.
//! Those identity addresses fall in PML4 slot 0, which is the user slot, which is no good.
//!
//! The window is one whole PML4 slot that is reserved at boot so every address space shares it

use core::sync::atomic::{AtomicU64, Ordering};

use x86_64::{
    VirtAddr,
    structures::paging::{Page, Size4KiB},
};

use crate::mm::address_space::{self, AddressSpaceError};

/// The PML4 slot used for the window
pub const MMIO_SLOT: usize = 511;

const SLOT_SIZE: u64 = 1 << 39;
const PAGE_SIZE: u64 = 4096;

/// Next unused virtual address in the window.
static NEXT_PAGE: AtomicU64 = AtomicU64::new(0);

fn window_base() -> u64 {
    VirtAddr::new_truncate((MMIO_SLOT as u64) << 39).as_u64()
}

/// Reserve the window's PML4 slot
pub fn init() -> Result<(), AddressSpaceError> {
    address_space::reserve_kernel_slot(MMIO_SLOT)?;
    NEXT_PAGE.store(window_base(), Ordering::Relaxed);
    Ok(())
}

/// Hand out the next free page of the window. The caller maps it with
/// whatever mapper it has for the master address space
pub fn reserve_page() -> Page<Size4KiB> {
    let addr = NEXT_PAGE.fetch_add(PAGE_SIZE, Ordering::Relaxed);
    // wrapping_sub because the end of slot 511 is the end of the address space.
    assert!(
        addr.wrapping_sub(window_base()) < SLOT_SIZE,
        "MMIO window exhausted or not initialised"
    );
    Page::containing_address(VirtAddr::new(addr))
}
