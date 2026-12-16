// Task management and scheduling.

use spin::{Lazy, Mutex};

use crate::tasks::scheduler::Scheduler;

pub mod elf;
pub mod scheduler;
pub mod switch;
pub mod syscall;
pub mod syscall_nums;
pub mod task;

/// Kernel stack size for each task, keep this a multiple of 16
pub const KERNEL_STACK_SIZE: usize = 16 * 1024;

/// Global scheduler instance.
pub static SCHEDULER: Lazy<Mutex<Scheduler>> = Lazy::new(|| Mutex::new(Scheduler::new()));

pub fn init() {
    syscall::init_syscalls();
}
