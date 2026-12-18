use crate::{
    mm::address_space::{AddressSpace, kernel_root},
    tasks::{KERNEL_STACK_SIZE, elf},
};
use alloc::boxed::Box;
use core::sync::atomic::{AtomicU64, Ordering};
use x86_64::{
    VirtAddr,
    structures::paging::{FrameAllocator, PhysFrame, Size4KiB},
};

use crate::gdt::GDT;

/// Counter for generating unique task IDs.
static NEXT_TASK_ID: AtomicU64 = AtomicU64::new(1);

/// Register state followed by the three-word, same-privilege-level `iretq`
/// frame. The field order must match the push order in `switch.rs`.
///
/// This is the common prefix of both kernel and user interrupt frames:
///
///   r15..rax, RIP, CS, RFLAGS
///
/// A privilege transition from Ring 3 also has user RSP and SS after RFLAGS.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct SavedContext {
    pub r15: u64,
    pub r14: u64,
    pub r13: u64,
    pub r12: u64,
    pub r11: u64,
    pub r10: u64,
    pub r9: u64,
    pub r8: u64,
    pub rbp: u64,
    pub rdi: u64,
    pub rsi: u64,
    pub rdx: u64,
    pub rcx: u64,
    pub rbx: u64,
    pub rax: u64,
    pub rip: u64,
    pub cs: u64,
    pub rflags: u64,
}

// These sizes are part of the assembly/Rust contract in switch.rs.
const _: () = assert!(core::mem::size_of::<SavedContext>() == 18 * 8);

/// Extra part of the initial `iretq` frame used to enter Ring 3.
#[repr(C)]
struct InitialUserContext {
    common: SavedContext,
    user_rsp: u64,
    user_ss: u64,
}

const _: () = assert!(core::mem::size_of::<InitialUserContext>() == 20 * 8);

#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct InitialKernelContext {
    common: SavedContext,
    kernel_rsp: u64,
    kernel_ss: u64,
}

const _: () = assert!(core::mem::size_of::<InitialKernelContext>() == 20 * 8);

/// Every task owns an aligned kernel stack. It contains the saved interrupt
/// frame while the task is not running.
#[repr(C, align(16))]
pub struct KernelStack {
    bytes: [u8; KERNEL_STACK_SIZE],
}

impl KernelStack {
    fn new() -> Box<Self> {
        Box::new(Self {
            bytes: [0; KERNEL_STACK_SIZE],
        })
    }

    fn top(&self) -> u64 {
        self.bytes.as_ptr() as u64 + KERNEL_STACK_SIZE as u64
    }
}

/// Task state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskState {
    Ready,
    Running,
    Sleeping,
}

/// Whether a task executes in userspace or kernel space.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskType {
    User,
    Kernel,
}

/// A task/process.
pub struct Task {
    pub id: u64,
    pub state: TaskState,

    /// RSP value pointing at the saved register/interrupt frame on this task's
    /// own kernel stack. The interrupt assembly restores directly from here.
    pub saved_rsp: u64,

    /// Entry address, retained for diagnostics; not used for context switching.
    pub entry_point: u64,

    pub task_type: TaskType,
    pub waiting_irq: Option<u8>,

    // Keep the allocation alive for as long as saved_rsp can point into it.
    kernel_stack: Box<KernelStack>,

    /// The task's own page tables. None for kernel tasks, which run on the master address space.
    ///
    /// Dropping this frees the task's memory, so a Task must only be dropped from
    /// thread context, and never while its address space is loaded in CR3
    address_space: Option<AddressSpace>,
}

impl Task {
    /// Create a new userspace task from an ELF binary.
    ///
    /// The ELF loader maps the image and its user stack. This function creates
    /// the first kernel-side saved context on the task's private kernel stack.
    ///
    /// # Safety
    /// ELF needs to be valid, idk
    pub unsafe fn from_elf(
        elf_data: &[u8],
        frame_allocator: &mut impl FrameAllocator<Size4KiB>,
        phys_mem_offset: VirtAddr,
    ) -> Result<Self, elf::Error> {
        let id = NEXT_TASK_ID.fetch_add(1, Ordering::SeqCst);

        let mut address_space = AddressSpace::new()
            .map_err(|_| elf::Error::MappingFailed("out of memory creating address space"))?;

        let elf::ElfLoadResult {
            entry_point,
            stack_top,
        } = elf::load_elf(
            elf_data,
            &mut address_space.mapper(),
            frame_allocator,
            phys_mem_offset,
        )?;

        let kernel_stack = KernelStack::new();
        let kernel_stack_top = kernel_stack.top();

        let user_code = (GDT.1.user_code.0 | 3) as u64;
        let user_data = (GDT.1.user_data.0 | 3) as u64;

        let initial_context = InitialUserContext {
            common: SavedContext {
                rip: entry_point,
                cs: user_code,
                // Reserved bit 1 must be set; IF enables maskable interrupts
                // after iretq enters userspace.
                rflags: 0x202,
                ..SavedContext::default()
            },
            user_rsp: stack_top,
            user_ss: user_data,
        };

        let saved_rsp = kernel_stack_top - core::mem::size_of::<InitialUserContext>() as u64;
        unsafe {
            (saved_rsp as *mut InitialUserContext).write(initial_context);
        }

        Ok(Self {
            id,
            state: TaskState::Ready,
            saved_rsp,
            entry_point,
            task_type: TaskType::User,
            waiting_irq: None,
            kernel_stack,
            address_space: Some(address_space),
        })
    }

    /// Create a kernel task from a function that must never return.
    pub fn new_kernel(function: fn() -> !) -> Self {
        let id = NEXT_TASK_ID.fetch_add(1, Ordering::SeqCst);
        let kernel_stack = KernelStack::new();
        let kernel_stack_top = kernel_stack.top();
        let entry_point = function as *const () as u64;

        let stack_top = kernel_stack_top;

        // Reserve a return address for the kernel task.
        let initial_rsp = stack_top - 8;

        unsafe {
            (initial_rsp as *mut u64).write(kernel_task_returned as *const () as u64);
        }

        // The full iretq frame is 20 words:
        // 15 registers + RIP + CS + RFLAGS + RSP + SS.
        let saved_rsp = initial_rsp - core::mem::size_of::<InitialKernelContext>() as u64;

        let initial_context = InitialKernelContext {
            common: SavedContext {
                rip: entry_point,
                cs: GDT.1.code.0 as u64,
                rflags: 0x2,
                ..SavedContext::default()
            },
            kernel_rsp: initial_rsp,
            kernel_ss: GDT.1.data.0 as u64,
        };

        unsafe {
            (saved_rsp as *mut InitialKernelContext).write(initial_context);
        }

        Self {
            id,
            state: TaskState::Ready,
            saved_rsp,
            entry_point,
            task_type: TaskType::Kernel,
            waiting_irq: None,
            kernel_stack,
            address_space: None,
        }
    }

    /// Top of this task's kernel stack. Used for TSS.RSP0 and SYSCALL entry.
    pub fn kernel_stack_top(&self) -> u64 {
        self.kernel_stack.top()
    }

    /// The PML4 to load into CR3 when this task runs
    pub fn page_table_root(&self) -> PhysFrame {
        match &self.address_space {
            Some(space) => space.root(),
            None => kernel_root(),
        }
    }
}

extern "C" fn kernel_task_returned() -> ! {
    // This is only a defensive sentinel: a function passed to new_kernel()
    // has type `fn() -> !` and must never reach its return address.
    loop {
        unsafe {
            core::arch::asm!("cli; hlt", options(nomem, nostack));
        }
    }
}
