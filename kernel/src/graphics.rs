// Tests and examples for the framebuffer

use crate::framebuffer::{self, Framebuffer};

pub fn test_framebuffer(fb: &mut Framebuffer) {
    fb.flip();

    // First test: Fill the back buffer with a solid color (green)
    unsafe {
        let back_buffer = fb.get_back_buffer_ptr();
        for y in 0..fb.height {
            for x in 0..fb.width {
                let offset = y * fb.stride + x;
                *back_buffer.add(offset) = 0x00FF00; // Green
            }
        }
    }

    fb.flip();

    // Second test: Draw a diagonal line (red)
    unsafe {
        let back_buffer = fb.get_back_buffer_ptr();
        for y in 0..fb.height {
            let offset = y * fb.stride + y;
            *back_buffer.add(offset) = 0xFF0000; // Red
        }
    }

    fb.flip();

    // Third test: Draw a rectangle (blue)
    unsafe {
        let back_buffer = fb.get_back_buffer_ptr();
        for y in 0..fb.height / 2 {
            for x in 0..fb.width / 2 {
                let offset = y * fb.stride + x;
                *back_buffer.add(offset) = 0x0000FF; // Blue
            }
        }
    }

    fb.flip();

    // Fourth test: Draw a gradient
    unsafe {
        let back_buffer = fb.get_back_buffer_ptr();
        for y in 0..400 {
            for x in 0..400 {
                let offset = (y + 200) * fb.stride + (x + 200);

                let r = (x * 255 / 400) as u32;
                let g = (y * 255 / 400) as u32;
                let b = 0;
                let color = (r << 16) | (g << 8) | b;
                *back_buffer.add(offset) = color;
            }
        }
    }

    fb.flip();
}

pub fn intro(fb: &mut Framebuffer, ticks: u64) {
    const MAX_TICKS: u64 = 100;
    const TEXT_WIDTH: usize = 200;
    const TEXT_HEIGHT: usize = 50;
    const LOGO_SIZE: usize = 100;
    const SPACING: usize = 20;

    const START_OFFSET: usize = 200;

    if ticks >= MAX_TICKS {
        return; // End of intro
    }

    let complete: f64 = ticks as f64 / MAX_TICKS as f64;

    let color: u32 = ((complete * 255.0) as u32) << 16
        | ((complete * 255.0) as u32) << 8
        | (complete * 255.0) as u32; // Fade from black to white

    let center_x = fb.width / 2;
    let center_y = fb.height / 2;

    let logo_x =
        center_x - LOGO_SIZE - SPACING / 2 - (START_OFFSET as f64 * (1.0 - complete)) as usize;
    let logo_y = center_y - LOGO_SIZE / 2;

    let text_x = center_x + SPACING / 2 + (START_OFFSET as f64 * (1.0 - complete)) as usize;
    let text_y = center_y - TEXT_HEIGHT / 2;

    let back_buffer = fb.get_back_buffer_ptr();

    unsafe {
        // Extremely fast for some reason
        core::ptr::write_bytes(back_buffer, 0, fb.stride * fb.height);
    }

    // Draw logo (simple square for now)
    unsafe {
        for y in 0..LOGO_SIZE {
            for x in 0..LOGO_SIZE {
                let offset = (logo_y + y) * fb.stride + (logo_x + x);
                *back_buffer.add(offset) = color; // Red
            }
        }
    }

    // Draw text (simple rectangle for now)
    unsafe {
        for y in 0..TEXT_HEIGHT {
            for x in 0..TEXT_WIDTH {
                let offset = (text_y + y) * fb.stride + (text_x + x);
                *back_buffer.add(offset) = color; // Green
            }
        }
    }

    fb.flip();
}
