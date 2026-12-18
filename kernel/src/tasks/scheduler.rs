use crate::{
    // serial_println,
    tasks::{
        SCHEDULER,
        task::{Task, TaskState, TaskType},
    },
};
use alloc::vec::Vec;
use x86_64::{
    instructions::interrupts,
    structures::paging::{PhysFrame, Size4KiB},
};

/// The per-task CPU state that must be installed on every task switch:
/// the kernel stack for syscalls/interrupts, and the page tables
#[derive(Clone, Copy)]
pub struct TaskEnv {
    pub stack_top: u64,
    pub root: PhysFrame<Size4KiB>,
}

/// An infinite loop that halts the CPU until the next interrupt
fn idle_task() -> ! {
    loop {
        interrupts::enable_and_hlt();
    }
}

/// Simple round-robin scheduler
// TODO: More advanced scheduling algorithms, inter-task communication, etc.
pub struct Scheduler {
    tasks: Vec<Task>,
    current: usize,
    initialized: bool,
}

impl Scheduler {
    pub fn new() -> Self {
        Self {
            tasks: Vec::new(),
            current: 0,
            initialized: false,
        }
    }

    /// Add a task to the scheduler
    pub fn add_task(&mut self, task: Task) {
        self.tasks.push(task);
    }

    /// Get the number of tasks
    pub fn task_count(&self) -> usize {
        self.tasks.len()
    }

    /// Mark scheduler as initialized and set first task as running
    pub fn start(&mut self) {
        if self.initialized {
            return;
        }

        // The idle task guarantees that there is always something runnable
        // when all ordinary tasks are sleeping or blocked.
        self.add_task(Task::new_kernel(idle_task));

        if let Some(first) = self
            .tasks
            .iter()
            .position(|task| task.state == TaskState::Ready)
        {
            self.current = first;
            self.tasks[first].state = TaskState::Running;
            self.initialized = true;
        }
    }

    /// Check if scheduler is initialized
    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    pub fn current_saved_rsp(&self) -> Option<u64> {
        self.tasks.get(self.current).map(|task| task.saved_rsp)
    }

    pub fn current_kernel_stack_top(&self) -> Option<u64> {
        self.tasks
            .get(self.current)
            .map(|task| task.kernel_stack_top())
    }

    /// Get current task ID
    pub fn current_task_id(&self) -> Option<u64> {
        self.tasks.get(self.current).map(|task| task.id)
    }

    pub fn current_task_type(&self) -> Option<TaskType> {
        self.tasks.get(self.current).map(|task| task.task_type)
    }

    /// Save the current interrupt-frame RSP and choose the next ready task.
    ///
    /// `interrupted_rsp` points at the saved GPRs on the current task's own
    /// kernel stack. Returning another task's saved_rsp makes the assembly
    /// switch stacks before restoring registers and executing iretq.
    pub fn schedule(&mut self, interrupted_rsp: u64) -> u64 {
        if !self.initialized || self.tasks.is_empty() {
            return interrupted_rsp;
        }

        let old = self.current;
        self.tasks[old].saved_rsp = interrupted_rsp;

        if self.tasks[old].state == TaskState::Running {
            self.tasks[old].state = TaskState::Ready;
        }

        let len = self.tasks.len();

        for offset in 1..=len {
            let candidate = (old + offset) % len;
            if self.tasks[candidate].state == TaskState::Ready {
                self.current = candidate;
                self.tasks[candidate].state = TaskState::Running;

                let next = &self.tasks[candidate];

                return next.saved_rsp;
            }
        }

        // shouldn't happen
        panic!("scheduler has no Ready task: idle-task invariant was violated");
    }

    /// Get a reference to a task by its ID
    pub fn get_task_by_id(&self, task_id: u64) -> Option<&Task> {
        self.tasks.iter().find(|task| task.id == task_id)
    }

    /// Get a mutable reference to a task by its ID
    pub fn get_task_by_id_mut(&mut self, task_id: u64) -> Option<&mut Task> {
        self.tasks.iter_mut().find(|task| task.id == task_id)
    }

    /// Put a task to sleep
    pub fn sleep_task(&mut self, task_id: u64) {
        if let Some(task) = self.get_task_by_id_mut(task_id) {
            task.state = TaskState::Sleeping;
            task.waiting_irq = None;
        }
    }

    /// Put the current task to sleep until an IRQ occurs
    pub fn sleep_task_irq(&mut self, task_id: u64, irq: u8) {
        if let Some(task) = self.get_task_by_id_mut(task_id) {
            task.state = TaskState::Sleeping;
            task.waiting_irq = Some(irq);
        }
    }

    /// Put the current task to sleep until an IRQ occurs
    pub fn sleep_current_task_irq(&mut self, irq: u8) {
        if let Some(current_id) = self.current_task_id() {
            self.sleep_task_irq(current_id, irq);
        }
    }

    /// Wake a sleeping task
    pub fn wake_task(&mut self, task_id: u64) {
        if let Some(task) = self.get_task_by_id_mut(task_id) {
            if task.state == TaskState::Sleeping {
                task.state = TaskState::Ready;
            }
            task.waiting_irq = None;
        }
    }

    // Wake all tasks sleeping on a specific IRQ
    pub fn wake_irq(&mut self, irq: u8) -> bool {
        let mut did_wake = false;

        for task in &mut self.tasks {
            if task.state == TaskState::Sleeping && task.waiting_irq == Some(irq) {
                task.waiting_irq = None;
                task.state = TaskState::Ready;
                did_wake = true;
            }
        }

        did_wake
    }

    /// Everything the CPU must be pointed at to run the current task
    pub fn current_env(&self) -> Option<TaskEnv> {
        self.tasks.get(self.current).map(|task| TaskEnv {
            stack_top: task.kernel_stack_top(),
            root: task.page_table_root(),
        })
    }
}

pub fn with_scheduler<R>(f: impl FnOnce(&mut Scheduler) -> R) -> R {
    interrupts::without_interrupts(|| f(&mut SCHEDULER.lock()))
}
