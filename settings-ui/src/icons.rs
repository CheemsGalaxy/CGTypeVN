use core::mem::{size_of, zeroed};
use core::ptr;

use slint::{Color, Image, Rgba8Pixel, SharedPixelBuffer};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, SelectObject,
};
use windows_sys::Win32::UI::Shell::ExtractIconExW;
use windows_sys::Win32::UI::WindowsAndMessaging::{DI_NORMAL, DestroyIcon, DrawIconEx, HICON};

const ICON_RENDER_SIZE: i32 = 32;

const MONOGRAM_PALETTE: [(u8, u8, u8); 8] = [
    (37, 99, 235),  // xanh dương
    (14, 116, 144), // xanh mòng két
    (5, 150, 105),  // xanh ngọc
    (124, 58, 237), // tím dịu
    (190, 24, 93),  // hồng đậm
    (217, 119, 6),  // hổ phách
    (220, 38, 38),  // đỏ san hô
    (71, 85, 105),  // xám đá
];

pub fn monogram_for_app(name: &str, executable: &str) -> (String, Color) {
    let source = if name.trim().is_empty() {
        executable.trim()
    } else {
        name.trim()
    };
    let letter = source
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().collect::<String>())
        .unwrap_or_else(|| "A".to_string());

    let mut hash = 0x811C_9DC5u32;
    for b in executable.trim().to_ascii_lowercase().as_bytes() {
        hash ^= *b as u32;
        hash = hash.wrapping_mul(0x0100_0193);
    }
    let (r, g, b) = MONOGRAM_PALETTE[(hash as usize) % MONOGRAM_PALETTE.len()];
    (letter, Color::from_rgb_u8(r, g, b))
}

pub fn extract_exe_icon_image(exe_path: &str) -> Option<Image> {
    let trimmed = exe_path.trim();
    if trimmed.is_empty() {
        return None;
    }

    let wide: Vec<u16> = trimmed.encode_utf16().chain(core::iter::once(0)).collect();
    let mut large_icon: HICON = ptr::null_mut();
    let extracted =
        unsafe { ExtractIconExW(wide.as_ptr(), 0, &mut large_icon, ptr::null_mut(), 1) };
    if extracted == 0 || large_icon.is_null() {
        if !large_icon.is_null() {
            unsafe { DestroyIcon(large_icon) };
        }
        return None;
    }

    let result = render_hicon_dual_pass(large_icon, ICON_RENDER_SIZE);
    unsafe { DestroyIcon(large_icon) };
    result
}

// vẽ icon lên nền đen và nền trắng để khôi phục chính xác kênh alpha cho cả icon 32bpp lẫn legacy
fn render_hicon_dual_pass(hicon: HICON, size: i32) -> Option<Image> {
    let black = draw_hicon_on_fill(hicon, size, 0x00)?;
    let white = draw_hicon_on_fill(hicon, size, 0xFF)?;

    let pixel_count = (size as usize) * (size as usize);
    let mut rgba = SharedPixelBuffer::<Rgba8Pixel>::new(size as u32, size as u32);
    let dst = rgba.make_mut_slice();
    let mut any_visible = false;

    for (i, dst_px) in dst.iter_mut().enumerate().take(pixel_count) {
        let off = i * 4;
        let bb = black[off] as i32;
        let bg = black[off + 1] as i32;
        let br = black[off + 2] as i32;

        let wb = white[off] as i32;
        let wg = white[off + 1] as i32;
        let wr = white[off + 2] as i32;

        let alpha = (255 - (wr - br))
            .max(255 - (wg - bg))
            .max(255 - (wb - bb))
            .clamp(0, 255) as u8;
        if alpha > 0 {
            any_visible = true;
        }
        *dst_px = Rgba8Pixel::new(
            (br as u8).min(alpha),
            (bg as u8).min(alpha),
            (bb as u8).min(alpha),
            alpha,
        );
    }

    if any_visible {
        Some(Image::from_rgba8_premultiplied(rgba))
    } else {
        None
    }
}

fn draw_hicon_on_fill(hicon: HICON, size: i32, fill_byte: u8) -> Option<Vec<u8>> {
    unsafe {
        let hdc = CreateCompatibleDC(ptr::null_mut());
        if hdc.is_null() {
            return None;
        }

        let mut bmi: BITMAPINFO = zeroed();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..zeroed()
        };

        let mut bits: *mut core::ffi::c_void = ptr::null_mut();
        let hbm = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
        if hbm.is_null() || bits.is_null() {
            if !hbm.is_null() {
                DeleteObject(hbm);
            }
            DeleteDC(hdc);
            return None;
        }

        let byte_len = (size as usize) * (size as usize) * 4;
        ptr::write_bytes(bits.cast::<u8>(), fill_byte, byte_len);

        let old_obj = SelectObject(hdc, hbm);
        let drawn = DrawIconEx(hdc, 0, 0, hicon, size, size, 0, ptr::null_mut(), DI_NORMAL);
        let out = if drawn != 0 {
            let mut copy = vec![0u8; byte_len];
            ptr::copy_nonoverlapping(bits.cast::<u8>(), copy.as_mut_ptr(), byte_len);
            Some(copy)
        } else {
            None
        };

        SelectObject(hdc, old_obj);
        DeleteObject(hbm);
        DeleteDC(hdc);
        out
    }
}

pub fn render_cgtype_logo_image(size: u32) -> Image {
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(size, size);
    let pixels = buffer.make_mut_slice();
    let s = size as f32;
    let scale = s / 32.0;

    for y in 0..size {
        for x in 0..size {
            let fx = (x as f32 + 0.5) / scale;
            let fy = (y as f32 + 0.5) / scale;

            let outer = rounded_rect_coverage(fx, fy, 1.0, 1.0, 30.0, 30.0, 7.0);
            if outer <= 0.0 {
                continue;
            }
            let inner = rounded_rect_coverage(fx, fy, 2.2, 2.2, 27.6, 27.6, 5.8);
            let rim = (outer - inner).clamp(0.0, 1.0);

            // dấu mũ (^) xanh ngọc phía trên chữ v cách điệu
            let hat_left = dist_to_segment(fx, fy, 11.5, 9.2, 16.0, 5.6);
            let hat_right = dist_to_segment(fx, fy, 16.0, 5.6, 20.5, 9.2);
            let hat_alpha = (0.5 - (hat_left.min(hat_right) - 1.35)).clamp(0.0, 1.0);

            // chữ v sắc nét màu trắng sáng
            let v_left = dist_to_segment(fx, fy, 9.2, 12.2, 16.0, 25.4);
            let v_right = dist_to_segment(fx, fy, 22.8, 12.2, 16.0, 25.4);
            let v_alpha = (0.5 - (v_left.min(v_right) - 1.9)).clamp(0.0, 1.0);

            let mut r = lerp_f32(22.0, 56.0, rim);
            let mut g = lerp_f32(27.0, 189.0, rim);
            let mut b = lerp_f32(36.0, 248.0, rim);

            r = lerp_f32(r, 56.0, hat_alpha);
            g = lerp_f32(g, 189.0, hat_alpha);
            b = lerp_f32(b, 248.0, hat_alpha);

            r = lerp_f32(r, 248.0, v_alpha);
            g = lerp_f32(g, 250.0, v_alpha);
            b = lerp_f32(b, 252.0, v_alpha);

            let a = (outer * 255.0).round().clamp(0.0, 255.0) as u8;
            let scale_a = a as f32 / 255.0;
            pixels[(y * size + x) as usize] = Rgba8Pixel::new(
                (r * scale_a).round().clamp(0.0, 255.0) as u8,
                (g * scale_a).round().clamp(0.0, 255.0) as u8,
                (b * scale_a).round().clamp(0.0, 255.0) as u8,
                a,
            );
        }
    }

    Image::from_rgba8_premultiplied(buffer)
}

fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

fn rounded_rect_coverage(x: f32, y: f32, left: f32, top: f32, w: f32, h: f32, r: f32) -> f32 {
    let cx = left + w * 0.5;
    let cy = top + h * 0.5;
    let hx = w * 0.5 - r;
    let hy = h * 0.5 - r;

    let dx = (x - cx).abs() - hx;
    let dy = (y - cy).abs() - hy;
    let outside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
    let inside = dx.max(dy).min(0.0);
    let sdf = outside + inside - r;
    (0.5 - sdf).clamp(0.0, 1.0)
}

fn dist_to_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let vx = bx - ax;
    let vy = by - ay;
    let wx = px - ax;
    let wy = py - ay;
    let len_sq = vx * vx + vy * vy;
    let t = if len_sq > 0.0 {
        ((wx * vx + wy * vy) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let proj_x = ax + t * vx;
    let proj_y = ay + t * vy;
    ((px - proj_x).powi(2) + (py - proj_y).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cgtype_logo_renders_visible_pixels_and_monogram_is_deterministic() {
        let img = render_cgtype_logo_image(32);
        let rgba = img.to_rgba8().expect("logo phải có buffer rgba8");
        assert_eq!(rgba.width(), 32);
        assert_eq!(rgba.height(), 32);
        assert!(rgba.as_slice().iter().any(|px| px.a > 0));

        let (letter_a, color_a) = monogram_for_app("", "code.exe");
        let (letter_b, color_b) = monogram_for_app("VS Code", "CODE.EXE");
        assert_eq!(letter_a, "C");
        assert_eq!(letter_b, "V");
        assert_eq!(color_a, color_b);
    }
}
