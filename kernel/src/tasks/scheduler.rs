use crate::tasks::{
    SCHEDULER,
    task::{Task, TaskContext, TaskState},
};
use alloc::vec::Vec;
use hashbrown::HashMap;
use x86_64::instructions::interrupts;

/// An infinite loop that halts the CPU until the next interrupt
fn idle_task() -> ! {
    loop {
        x86_64::instructions::interrupts::enable_and_hlt();
    }
}

/// Simple round-robin scheduler
// TODO: More advanced scheduling algorithms, task sleeping/waking, inter-task communication, etc.
pub struct Scheduler {
    tasks: Vec<Task>,
    waiting_for_irgs: HashMap<u8, Vec<u64>>, // Map each IRQ number to a list of task IDs waiting for it
    current: usize,
    initialized: bool,
}

impl Scheduler {
    pub fn new() -> Self {
        Self {
            tasks: Vec::new(),
            waiting_for_irgs: HashMap::new(),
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
        // Add idle task as the last task
        self.add_task(Task::new_kernel(idle_task));

        if !self.tasks.is_empty() {
            // Find first Ready task
            let mut first = 0;
            while first < self.tasks.len() && self.tasks[first].state != TaskState::Ready {
                first += 1;
            }
            if first < self.tasks.len() {
                self.current = first;
                self.tasks[self.current].state = TaskState::Running;
                self.initialized = true;
            }
        }
    }

    /// Check if scheduler is initialized
    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    /// Get the current task's context (for initial switch)
    pub fn current_context(&self) -> Option<&TaskContext> {
        if self.tasks.is_empty() {
            None
        } else {
            Some(&self.tasks[self.current].context)
        }
    }

    /// Get mutable reference to current task's context
    pub fn current_context_mut(&mut self) -> Option<&mut TaskContext> {
        if self.tasks.is_empty() {
            None
        } else {
            Some(&mut self.tasks[self.current].context)
        }
    }

    /// Get current task's kernel stack top (for TSS RSP0)
    pub fn current_kernel_stack_top(&self) -> Option<u64> {
        if self.tasks.is_empty() {
            None
        } else {
            Some(self.tasks[self.current].kernel_stack_top())
        }
    }

    /// Get current task ID
    pub fn current_task_id(&self) -> Option<u64> {
        if self.tasks.is_empty() {
            None
        } else {
            Some(self.tasks[self.current].id)
        }
    }

    /// Schedule the next task (round-robin)
    /// Returns (old_context_ptr, new_context_ptr, new_kernel_stack_top)
    pub fn schedule(&mut self) -> Option<(*mut TaskContext, *const TaskContext, u64)> {
        if self.tasks.len() < 2 {
            return None; // Nothing to switch to
        }

        // Save current task as Ready if it was Running
        if self.tasks[self.current].state == TaskState::Running {
            self.tasks[self.current].state = TaskState::Ready;
        }
        let old_context = &mut self.tasks[self.current].context as *mut TaskContext;

        // Find the next ready task, or return if none are ready
        let mut next = (self.current + 1) % self.tasks.len();
        let mut checked = 0;
        while self.tasks[next].state != TaskState::Ready && checked < self.tasks.len() {
            next = (next + 1) % self.tasks.len();
            checked += 1;
        }

        if checked == self.tasks.len() {
            // No other tasks are ready, and current task is not ready
            // (Wait, idle task should always be ready...). Just return None for safety.
            return None;
        }

        self.current = next;

        // Mark new task as Running
        self.tasks[self.current].state = TaskState::Running;
        let new_context = &self.tasks[self.current].context as *const TaskContext;
        let new_kernel_stack = self.tasks[self.current].kernel_stack_top();

        Some((old_context, new_context, new_kernel_stack))
    }

    /// Get a reference to a task by its ID
    pub fn get_task_by_id(&self, task_id: u64) -> Option<&Task> {
        // TODO: use a hashmap
        self.tasks.iter().find(|t| t.id == task_id)
    }

    /// Get a mutable reference to a task by its ID
    pub fn get_task_by_id_mut(&mut self, task_id: u64) -> Option<&mut Task> {
        // TODO: use a hashmap
        self.tasks.iter_mut().find(|t| t.id == task_id)
    }

    /// Put a task to sleep
    pub fn sleep_task(&mut self, task_id: u64) {
        if let Some(task) = self.get_task_by_id_mut(task_id) {
            task.state = TaskState::Sleeping;
        }
    }

    /// Put the current task to sleep
    pub fn sleep_current_task(&mut self) {
        if let Some(current_id) = self.current_task_id() {
            self.sleep_task(current_id);
        }
    }

    /// Put the current task to sleep until an IRQ occurs
    pub fn sleep_task_irq(&mut self, task_id: u64, irq: u8) {
        if let Some(task) = self.get_task_by_id_mut(task_id) {
            task.state = TaskState::Sleeping;
            let list = self.waiting_for_irgs.entry(irq).or_default();
            if !list.contains(&task_id) {
                list.push(task_id);
            }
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
            task.state = TaskState::Ready;
        }
    }

    // Wake all tasks sleeping on a specific IRQ
    pub fn wake_tasks_irq(&mut self, irq: u8) {
        if let Some(task_ids) = self.waiting_for_irgs.remove(&irq) {
            for task_id in task_ids {
                self.wake_task(task_id);
            }
        }
    }
}

pub fn with_scheduler<R>(f: impl FnOnce(&mut Scheduler) -> R) -> R {
    interrupts::without_interrupts(|| f(&mut SCHEDULER.lock()))
}
