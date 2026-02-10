// Tests and examples for the framebuffer

use crate::framebuffer::Framebuffer;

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
