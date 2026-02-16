use x86_64::instructions::port::Port;

/// sys_port_out syscall
/// This syscall allows user-space programs to write a byte to an I/O port.
/// It takes two arguments: the port number and the value to write.
/// Returns 0 on success, or -1 on failure.
pub fn syscall_entry(arg1: u64, arg2: u64) -> u64 {
    let port = arg1 as u16;
    let value = arg2 as u8;

    // TODO: check driver permissions
    unsafe { Port::<u8>::new(port).write(value) };
    0
}
