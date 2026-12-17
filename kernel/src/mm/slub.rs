use core::mem;
use core::ptr::{self, NonNull};

pub const PAGE_SIZE: usize = 4096; // 4KiB pages

/// Provides contiguous blocks of pages to the SLUB allocator.
///
/// order == 0 means one page, order == 1 means two contiguous pages,
/// order == 2 means four contiguous pages, and so on.
pub trait PageProvider {
    fn alloc_pages(&mut self, order: usize) -> Option<*mut u8>;
    /// # Safety
    unsafe fn free_pages(&mut self, ptr: *mut u8, order: usize);
}

/// Metadata stored at the beginning of every slab page.
pub struct SlabHeader {
    /// Pointer to the next slab in the partial list.
    next_slab: Option<NonNull<SlabHeader>>,
    /// Head of the free object list within this slab.
    freelist: Option<NonNull<FreeObject>>,
    /// Number of objects currently in use in this slab.
    in_use: usize,
}

/// A node in the free list, embedded in the free memory slots.
pub struct FreeObject {
    next: Option<NonNull<FreeObject>>,
}

/// A Slab Cache for a specific object size.
pub struct SCache {
    /// List of partial slabs (slabs with some free objects).
    partial: Option<NonNull<SlabHeader>>,
    /// Size of objects in this cache.
    size: usize,
}

unsafe impl Send for SCache {}

impl SCache {
    pub const fn new(size: usize) -> Self {
        Self {
            partial: None,
            size,
        }
    }

    pub fn alloc(&mut self, provider: &mut impl PageProvider) -> Option<*mut u8> {
        // 1. Check partial list
        if let Some(mut slab_ptr) = self.partial {
            let slab = unsafe { slab_ptr.as_mut() };

            if let Some(mut obj_ptr) = slab.freelist {
                let obj = unsafe { obj_ptr.as_mut() };
                slab.freelist = obj.next;
                slab.in_use += 1;

                // If this slab became full, remove it from the partial list.
                if slab.freelist.is_none() {
                    self.partial = slab.next_slab;
                    slab.next_slab = None;
                }

                return Some(obj_ptr.as_ptr() as *mut u8);
            }

            // Defensive recovery if the partial-list invariant was violated
            self.partial = slab.next_slab;
            return self.alloc(provider);
        }

        // 2. No partial slab exists: allocate one 4 KiB page for this cache
        let page_ptr = provider.alloc_pages(0)?;
        let slab_ptr = page_ptr as *mut SlabHeader;
        let header_size = mem::size_of::<SlabHeader>();

        // Cache sizes are powers of two, so this also aligns every object to
        // at least the cache's object-size alignment
        let align_mask = self.size - 1;
        let object_start_offset = (header_size + align_mask) & !align_mask;
        if object_start_offset >= PAGE_SIZE {
            unsafe { provider.free_pages(page_ptr, 0) };
            return None;
        }

        let object_start = unsafe { page_ptr.add(object_start_offset) };
        let capacity = (PAGE_SIZE - object_start_offset) / self.size;
        if capacity == 0 {
            unsafe { provider.free_pages(page_ptr, 0) };
            return None;
        }

        // Build the free-object list backwards so its head is the first slot
        let mut next_ptr: Option<NonNull<FreeObject>> = None;
        for i in (0..capacity).rev() {
            let object = unsafe { object_start.add(i * self.size) } as *mut FreeObject;
            unsafe { (*object).next = next_ptr };
            next_ptr = NonNull::new(object);
        }

        let mut slab = SlabHeader {
            next_slab: None,
            freelist: next_ptr,
            in_use: 0,
        };

        // Allocate the first object immediately
        let mut obj_ptr = slab.freelist?;
        let obj = unsafe { obj_ptr.as_mut() };
        slab.freelist = obj.next;
        slab.in_use = 1;

        if slab.freelist.is_some() {
            slab.next_slab = self.partial;
            self.partial = NonNull::new(slab_ptr);
        }

        unsafe { ptr::write(slab_ptr, slab) };
        Some(obj_ptr.as_ptr() as *mut u8)
    }

    /// Dealloc a page
    ///
    /// # Safety
    /// page needs to be allocated by the slub allocator
    pub unsafe fn dealloc(&mut self, allocation: *mut u8, provider: &mut impl PageProvider) {
        // Slab pages are allocated at order 0 and are page-aligned
        let page_ptr = (allocation as usize & !(PAGE_SIZE - 1)) as *mut u8;
        let slab_ptr = page_ptr as *mut SlabHeader;
        let slab = unsafe { &mut *slab_ptr };

        let obj_ptr = allocation as *mut FreeObject;
        unsafe { (*obj_ptr).next = slab.freelist };
        slab.freelist = NonNull::new(obj_ptr);
        slab.in_use -= 1;

        if slab.in_use == 0 {
            self.remove_slab_from_partial(slab_ptr as *mut u8);
            unsafe { provider.free_pages(page_ptr, 0) };
        } else if unsafe { (*obj_ptr).next.is_none() } {
            // The slab was full and has just become partial again.
            slab.next_slab = self.partial;
            self.partial = NonNull::new(slab_ptr);
        }
    }

    fn remove_slab_from_partial(&mut self, slab_ptr: *mut u8) {
        let mut current = &mut self.partial;
        while let Some(mut node) = *current {
            if node.as_ptr() as *mut u8 == slab_ptr {
                unsafe { *current = node.as_mut().next_slab };
                return;
            }

            unsafe { current = &mut node.as_mut().next_slab };
        }
    }
}
