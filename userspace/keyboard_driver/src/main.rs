#![no_std]
#![no_main]

use core::arch::{asm, global_asm};

#[unsafe(no_mangle)]
fn main() -> ! {
    write_str("keyboard driver ready\n");

    let mut extended = false;

    loop {
        // Wait for the next scancode to be available via an interrupt, then read it using sys_port_in
        wair_irq(1); // Wait for IRQ 1 (keyboard)
        loop {
            let st = port_in(0x64);
            if st & 0x01 == 0 {
                break;
            } // output buffer empty
            let sc = port_in(0x60);
            if st & 0x20 != 0 {
                continue;
            } // mouse byte, not ours

            write_str("IRQ 1 received\n");

            let scancode = port_in(0x60);

            if scancode == 0xE0 {
                extended = true;
                continue;
            }

            if scancode & 0x80 != 0 {
                extended = false;
                continue;
            }

            if let Some(text) = decode_scancode(scancode, extended) {
                write_str(text);
            } else {
                write_unknown_scancode(scancode, extended);
            }

            extended = false;
        }
    }
}

fn wair_irq(irq: u8) {
    unsafe {
        asm!(
            "mov rax, 32", // syscall number for wair_irq
            "mov rdi, {irq}",
            "syscall",
            irq = in(reg) irq as u64,
            lateout("rax") _,
            lateout("rcx") _,
            lateout("r11") _,
            options(nostack)
        );
    }
}

fn write_str(text: &str) {
    unsafe {
        asm!(
            "syscall",
            inlateout("rax") 1u64 => _,
            in("rdi") 1u64,
            in("rsi") text.as_ptr(),
            in("rdx") text.len(),
            lateout("rcx") _,
            lateout("r11") _,
            options(nostack)
        );
    }
}

fn port_in(port: u16) -> u8 {
    let value: u64;
    unsafe {
        asm!(
            "syscall",
            inlateout("rax") 16u64 => value,
            in("rdi") port as u64,
            lateout("rcx") _,
            lateout("r11") _,
            options(nostack)
        );
    }
    value as u8
}

fn decode_scancode(scancode: u8, extended: bool) -> Option<&'static str> {
    if extended {
        return match scancode {
            0x48 => Some("up\n"),
            0x50 => Some("down\n"),
            0x4B => Some("left\n"),
            0x4D => Some("right\n"),
            _ => None,
        };
    }

    match scancode {
        0x01 => Some("esc\n"),
        0x02 => Some("1\n"),
        0x03 => Some("2\n"),
        0x04 => Some("3\n"),
        0x05 => Some("4\n"),
        0x06 => Some("5\n"),
        0x07 => Some("6\n"),
        0x08 => Some("7\n"),
        0x09 => Some("8\n"),
        0x0A => Some("9\n"),
        0x0B => Some("0\n"),
        0x0C => Some("-\n"),
        0x0D => Some("=\n"),
        0x0E => Some("backspace\n"),
        0x0F => Some("tab\n"),
        0x10 => Some("q\n"),
        0x11 => Some("w\n"),
        0x12 => Some("e\n"),
        0x13 => Some("r\n"),
        0x14 => Some("t\n"),
        0x15 => Some("y\n"),
        0x16 => Some("u\n"),
        0x17 => Some("i\n"),
        0x18 => Some("o\n"),
        0x19 => Some("p\n"),
        0x1A => Some("[\n"),
        0x1B => Some("]\n"),
        0x1C => Some("enter\n"),
        0x1E => Some("a\n"),
        0x1F => Some("s\n"),
        0x20 => Some("d\n"),
        0x21 => Some("f\n"),
        0x22 => Some("g\n"),
        0x23 => Some("h\n"),
        0x24 => Some("j\n"),
        0x25 => Some("k\n"),
        0x26 => Some("l\n"),
        0x27 => Some(";\n"),
        0x28 => Some("'\n"),
        0x29 => Some("`\n"),
        0x2B => Some("\\\n"),
        0x2C => Some("z\n"),
        0x2D => Some("x\n"),
        0x2E => Some("c\n"),
        0x2F => Some("v\n"),
        0x30 => Some("b\n"),
        0x31 => Some("n\n"),
        0x32 => Some("m\n"),
        0x33 => Some(",\n"),
        0x34 => Some(".\n"),
        0x35 => Some("/\n"),
        0x39 => Some("space\n"),
        _ => None,
    }
}

fn write_unknown_scancode(scancode: u8, extended: bool) {
    let mut message = *b"scancode 0x00\n";
    let mut index = 10;

    if extended {
        message = *b"scancode e000\n";
        index = 10;
        message[10] = hex_digit((scancode >> 4) & 0x0F);
        message[11] = hex_digit(scancode & 0x0F);
        write_bytes(&message);
        return;
    }

    message[index] = hex_digit((scancode >> 4) & 0x0F);
    message[index + 1] = hex_digit(scancode & 0x0F);
    write_bytes(&message);
}

fn write_bytes(bytes: &[u8]) {
    unsafe {
        asm!(
            "syscall",
            inlateout("rax") 1u64 => _,
            in("rdi") 1u64,
            in("rsi") bytes.as_ptr(),
            in("rdx") bytes.len(),
            lateout("rcx") _,
            lateout("r11") _,
            options(nostack)
        );
    }
}

fn hex_digit(value: u8) -> u8 {
    match value {
        0..=9 => b'0' + value,
        10..=15 => b'a' + (value - 10),
        _ => b'?',
    }
}

#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {
        unsafe {
            asm!("pause", options(nomem, nostack, preserves_flags));
        }
    }
}

global_asm!(
    r#".global _start
_start:
    call main
"#
);
