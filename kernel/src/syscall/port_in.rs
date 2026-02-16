use x86_64::instructions::port::Port;

/// sys_port_in syscall
/// This syscall allows user-space programs to read a byte from an I/O port.
/// It takes one argument: the port number to read from.
/// Returns the byte read from the port on success, or -1 on failure.
pub fn syscall_entry(arg1: u64) -> u64 {
    let port = arg1 as u16;

    // TODO: check driver permissions
    let value = unsafe { Port::<u8>::new(port).read() };
    value as u64
}
