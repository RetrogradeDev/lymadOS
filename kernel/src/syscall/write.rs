use crate::{serial_print, serial_println};

// Syscall 1: write - write string to fd
// arg1 = fd (1 = stdout)
// arg2 = pointer to the string in userspace
// arg3 = length of the string
// Returns: 0 on success, error code on failure
pub fn syscall_entry(arg1: u64, arg2: u64, arg3: u64) -> u64 {
    if arg1 != 1 {
        // Only stdout (fd=1) is supported for now
        return 1; // EBADF - bad file descriptor
    }

    match read_user_bytes(arg2, arg3) {
        Some(msg) => {
            // Convert to string
            let msg = alloc::string::String::from_utf8_lossy(&msg);

            serial_print!("[user] {}", msg);
            0 // Success
        }
        None => {
            serial_println!(
                "[kernel] write: invalid user pointer {:#x} or length {}",
                arg2,
                arg3
            );
            14 // EFAULT - bad address
        }
    }
}

/// User space address limit - addresses above this are kernel space
/// Our kernel is mapped in the higher half, so user addresses should be below this
const USER_SPACE_LIMIT: u64 = 0x0000_8000_0000_0000;

/// Safely read a fixed-length buffer from user memory
///
/// Returns None if:
/// - The pointer is in kernel space
/// - The buffer would extend into kernel space
fn read_user_bytes(ptr: u64, len: u64) -> Option<alloc::vec::Vec<u8>> {
    use alloc::vec::Vec;

    // Validate pointer is in user space
    if ptr >= USER_SPACE_LIMIT || ptr == 0 {
        return None;
    }

    // Check that the entire buffer is in user space
    let end_addr = ptr.checked_add(len)?;
    if end_addr > USER_SPACE_LIMIT {
        return None;
    }

    let mut result = Vec::with_capacity(len as usize);

    for i in 0..len {
        let addr = ptr + i as u64;
        let byte = unsafe { *(addr as *const u8) };
        result.push(byte);
    }

    Some(result)
}
