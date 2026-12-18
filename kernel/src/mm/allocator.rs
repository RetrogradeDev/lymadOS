use crate::mm::buddy::BuddyAllocator;
use crate::mm::slub::{PAGE_SIZE, PageProvider, SCache};
use core::alloc::{GlobalAlloc, Layout};
use core::ptr;
use spin::Mutex;
use x86_64::structures::paging::{PhysFrame, Size4KiB};

pub struct GlobalPageAllocator {
    frame_allocator: BuddyAllocator,
}

impl PageProvider for GlobalPageAllocator {
    /// Allocate a physically contiguous block of 2^order 4 KiB pages
    fn alloc_pages(&mut self, order: usize) -> Option<*mut u8> {
        // BuddyAllocator returns a pointer in the kernel's physical-memory
        // direct-map region, which is the address space used by the heap.
        unsafe { self.frame_allocator.alloc(order) }
    }

    /// Free a block previously allocated with the same order
    ///
    /// # Safety
    /// needs to be valid block
    unsafe fn free_pages(&mut self, ptr: *mut u8, order: usize) {
        unsafe { self.frame_allocator.dealloc(ptr, order) };
    }
}

static PAGE_ALLOCATOR: Mutex<Option<GlobalPageAllocator>> = Mutex::new(None);

pub struct SlubAllocator {
    caches: [Mutex<SCache>; 8], // 16, 32, 64, 128, 256, 512, 1024, 2048
}

impl SlubAllocator {
    pub const fn new() -> Self {
        Self {
            caches: [
                Mutex::new(SCache::new(16)),
                Mutex::new(SCache::new(32)),
                Mutex::new(SCache::new(64)),
                Mutex::new(SCache::new(128)),
                Mutex::new(SCache::new(256)),
                Mutex::new(SCache::new(512)),
                Mutex::new(SCache::new(1024)),
                Mutex::new(SCache::new(2048)),
            ],
        }
    }
}

/// Return the SLUB cache index for an allocation which fits in a slab object
/// size must be <= 2048
fn size_class_index(size: usize) -> usize {
    if size <= 16 {
        0
    } else if size <= 32 {
        1
    } else if size <= 64 {
        2
    } else if size <= 128 {
        3
    } else if size <= 256 {
        4
    } else if size <= 512 {
        5
    } else if size <= 1024 {
        6
    } else {
        7
    }
}

/// Calculate the buddy order needed for an allocation of x bytes.
/// The result reserves a contiguous, power-of-two number of 4 KiB pages
fn buddy_order_for_bytes(bytes: usize) -> Option<usize> {
    let bytes = bytes.max(1);
    let pages = bytes.checked_add(PAGE_SIZE - 1)? / PAGE_SIZE;

    let mut block_pages = 1usize;
    let mut order = 0usize;
    while block_pages < pages {
        block_pages = block_pages.checked_mul(2)?;
        order += 1;
    }

    Some(order)
}

unsafe impl GlobalAlloc for SlubAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // The returned allocation must satisfy both its size and alignment.
        // Small allocations use a cache whose object size is at least both;
        // larger allocations use a contiguous buddy block.
        let required = layout.size().max(layout.align()).max(1);

        if required > 2048 {
            let Some(order) = buddy_order_for_bytes(required) else {
                return ptr::null_mut();
            };

            let mut provider = PAGE_ALLOCATOR.lock();
            return match provider.as_mut() {
                Some(provider) => provider.alloc_pages(order).unwrap_or(ptr::null_mut()),
                None => ptr::null_mut(),
            };
        }

        let index = size_class_index(required);
        let mut cache = self.caches[index].lock();
        let mut provider = PAGE_ALLOCATOR.lock();

        match provider.as_mut() {
            Some(provider) => cache.alloc(provider).unwrap_or(ptr::null_mut()),
            None => ptr::null_mut(),
        }
    }

    unsafe fn dealloc(&self, allocation: *mut u8, layout: Layout) {
        let required = layout.size().max(layout.align()).max(1);

        if required > 2048 {
            let Some(order) = buddy_order_for_bytes(required) else {
                // The original allocation could not have been created with a
                // valid layout if this calculation overflows.
                return;
            };

            let mut provider = PAGE_ALLOCATOR.lock();
            if let Some(provider) = provider.as_mut() {
                unsafe { provider.free_pages(allocation, order) };
            }
            return;
        }

        let index = size_class_index(required);
        let mut cache = self.caches[index].lock();
        let mut provider = PAGE_ALLOCATOR.lock();

        if let Some(provider) = provider.as_mut() {
            unsafe { cache.dealloc(allocation, provider) };
        }
    }
}

#[cfg(not(feature = "no_global_allocator"))] // Fixes issues with tests
#[global_allocator]
static ALLOCATOR: SlubAllocator = SlubAllocator::new();

pub fn init_heap(offset: usize) {
    let mut provider = PAGE_ALLOCATOR.lock();

    // Initialize directly in the Option to avoid stack overflow
    *provider = Some(GlobalPageAllocator {
        frame_allocator: BuddyAllocator::new(),
    });

    if let Some(p) = provider.as_mut() {
        p.frame_allocator.set_offset(offset);
    }
}

/// Add a physical frame to the buddy allocator
/// This should be called for each free frame detected during memory map parsing
///
/// # Safety
/// The caller must ensure that the provided frame is valid and not already in use, as this can lead to memory corruption if misused.
pub unsafe fn add_frame(start: *mut u8) {
    let mut provider = PAGE_ALLOCATOR.lock();
    if let Some(p) = provider.as_mut() {
        unsafe { p.frame_allocator.add_frame(start) };
    }
}

/// Allocate a physical frame from the buddy allocator
/// Returns the physical frame, or None if no frames are available
pub fn allocate_frame() -> Option<PhysFrame<Size4KiB>> {
    use x86_64::structures::paging::FrameAllocator;

    let mut provider = PAGE_ALLOCATOR.lock();
    if let Some(p) = provider.as_mut() {
        p.frame_allocator.allocate_frame()
    } else {
        None
    }
}

/// Return a physical frame to the buddy allocator.
///
/// # Safety
/// The caller must not use the frame afterwards, and it must have come from allocate_frame
pub fn deallocate_frame(frame: PhysFrame<Size4KiB>) {
    let mut provider = PAGE_ALLOCATOR.lock();
    if let Some(p) = provider.as_mut() {
        p.frame_allocator.free_frame(frame);
    }
}
