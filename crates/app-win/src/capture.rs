use std::ffi::c_void;
use std::ptr;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
    SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, SRCCOPY,
};

/// In-memory BGRA32 image buffer. Automatically zeroed on Drop so screen pixels never linger in RAM.
pub struct BgraImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Drop for BgraImage {
    fn drop(&mut self) {
        self.pixels.fill(0);
    }
}

/// Captures ONLY the specified virtual-screen rectangle directly into RAM (zero disk files, zero clipboard).
pub fn capture_rect_in_ram(x: i32, y: i32, w: i32, h: i32) -> Result<BgraImage, String> {
    if w < 4 || h < 4 {
        return Err("المنطقة المحددة صغيرة جداً".to_string());
    }
    if w > 6000 || h > 4000 {
        return Err("المنطقة المحددة كبيرة جداً".to_string());
    }

    unsafe {
        let screen_dc = GetDC(HWND::default());
        if screen_dc.is_invalid() {
            return Err("تعذر الوصول لشاشة العرض".to_string());
        }

        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_invalid() {
            let _ = ReleaseDC(HWND::default(), screen_dc);
            return Err("CreateCompatibleDC failed".to_string());
        }

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits: *mut c_void = ptr::null_mut();
        let hbm = match CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(b) => b,
            Err(e) => {
                let _ = DeleteDC(mem_dc);
                let _ = ReleaseDC(HWND::default(), screen_dc);
                return Err(format!("CreateDIBSection failed: {e}"));
            }
        };

        let old_obj = SelectObject(mem_dc, hbm);
        let blt_ok = BitBlt(mem_dc, 0, 0, w, h, screen_dc, x, y, SRCCOPY | CAPTUREBLT).is_ok();

        let byte_len = (w as usize) * (h as usize) * 4;
        let mut pixels = vec![0u8; byte_len];
        if blt_ok && !bits.is_null() {
            ptr::copy_nonoverlapping(bits as *const u8, pixels.as_mut_ptr(), byte_len);
            // GDI BitBlt leaves alpha bytes as 0; set to 255 for WinRT SoftwareBitmap Premultiplied BGRA8
            for chunk in pixels.chunks_exact_mut(4) {
                chunk[3] = 255;
            }
        }

        let _ = SelectObject(mem_dc, old_obj);
        let _ = DeleteObject(hbm);
        let _ = DeleteDC(mem_dc);
        let _ = ReleaseDC(HWND::default(), screen_dc);

        if !blt_ok {
            return Err("فشل التقاط المنطقة من الشاشة".to_string());
        }

        Ok(BgraImage {
            width: w as u32,
            height: h as u32,
            pixels,
        })
    }
}

/// Improves Windows OCR accuracy on small fonts, dark-mode UIs, and tight selections:
/// - Automatically inverts clean dark-mode backgrounds into dark-on-light (fixes small `g` -> `a` misreads!)
/// - Crisp separable Catmull-Rom bicubic upscaling (3x for very tiny strips, 2x for small regions)
///   preserving thin 1px letter strokes like `g` descenders and `tt` gaps without bilinear blur
/// - Adds 20px border padding matching the edge background color so tight selections never clip letters
pub fn preprocess_for_ocr(mut img: BgraImage) -> BgraImage {
    let border = analyze_border(&img);

    // Windows.Media.Ocr is noticeably more accurate on dark text over light paper than dark-mode UI.
    // Invert ONLY when the crop has a uniform dark background (not busy colorful video/photos!).
    if border.median_luma < 115 && border.luma_spread < 45 && has_brighter_foreground(&img, border.median_luma) {
        invert_rgb_in_place(&mut img);
    }

    let scale = if img.height <= 38 && img.width * 3 <= 3200 && img.height * 3 <= 2200 {
        3
    } else if (img.height < 140 || img.width < 320)
        && img.width * 2 <= 3200
        && img.height * 2 <= 2200
    {
        2
    } else {
        1
    };

    let working = if scale > 1 {
        upscale_bicubic(&img, scale)
    } else {
        img
    };

    add_edge_padding(&working, 20)
}

fn invert_rgb_in_place(img: &mut BgraImage) {
    for px in img.pixels.chunks_exact_mut(4) {
        px[0] = 255 - px[0];
        px[1] = 255 - px[1];
        px[2] = 255 - px[2];
        px[3] = 255;
    }
}

fn has_brighter_foreground(src: &BgraImage, bg_luma: u8) -> bool {
    let w = src.width as usize;
    let h = src.height as usize;
    let step = ((w * h) / 400).max(1);
    let threshold = bg_luma.saturating_add(40);
    let mut hits = 0usize;
    for i in (0..(w * h)).step_by(step) {
        let p = i * 4;
        let y = ((src.pixels[p + 2] as u32 * 77
            + src.pixels[p + 1] as u32 * 150
            + src.pixels[p] as u32 * 29)
            >> 8) as u8;
        if y >= threshold {
            hits += 1;
            if hits >= 3 {
                return true;
            }
        }
    }
    false
}

/// Catmull-Rom cubic interpolation weight (sharp, preserves thin 1px glyph strokes).
#[inline]
fn catmull_rom(t: f32) -> f32 {
    let a = t.abs();
    if a < 1.0 {
        (1.5 * a - 2.5) * a * a + 1.0
    } else if a < 2.0 {
        ((-0.5 * a + 2.5) * a - 4.0) * a + 2.0
    } else {
        0.0
    }
}

/// Fast separable Catmull-Rom bicubic upscaler (horizontal pass -> vertical pass).
pub(crate) fn upscale_bicubic(src: &BgraImage, factor: u32) -> BgraImage {
    let sw = src.width as usize;
    let sh = src.height as usize;
    let f = factor as usize;
    let dw = sw * f;
    let dh = sh * f;
    let inv_f = 1.0 / (factor as f32);

    // Precompute horizontal tap indices & weights once
    let mut hx_idx = Vec::with_capacity(dw * 4);
    let mut hx_w = Vec::with_capacity(dw * 4);
    for dx in 0..dw {
        let gx = (dx as f32 + 0.5) * inv_f - 0.5;
        let base = gx.floor() as isize;
        let frac = gx - base as f32;
        for k in -1..=2 {
            hx_idx.push((base + k).clamp(0, sw as isize - 1) as usize);
            hx_w.push(catmull_rom(frac - k as f32));
        }
    }

    // Horizontal pass: sw x sh -> dw x sh (f32 RGB interleaved for precision)
    let mut tmp = vec![0.0_f32; dw * sh * 3];
    for y in 0..sh {
        let src_row = y * sw * 4;
        let tmp_row = y * dw * 3;
        for dx in 0..dw {
            let t = dx * 4;
            let mut b = 0.0_f32;
            let mut g = 0.0_f32;
            let mut r = 0.0_f32;
            for j in 0..4 {
                let p = src_row + hx_idx[t + j] * 4;
                let w = hx_w[t + j];
                b += src.pixels[p] as f32 * w;
                g += src.pixels[p + 1] as f32 * w;
                r += src.pixels[p + 2] as f32 * w;
            }
            let out_p = tmp_row + dx * 3;
            tmp[out_p] = b;
            tmp[out_p + 1] = g;
            tmp[out_p + 2] = r;
        }
    }

    // Precompute vertical tap indices & weights
    let mut hy_idx = Vec::with_capacity(dh * 4);
    let mut hy_w = Vec::with_capacity(dh * 4);
    for dy in 0..dh {
        let gy = (dy as f32 + 0.5) * inv_f - 0.5;
        let base = gy.floor() as isize;
        let frac = gy - base as f32;
        for k in -1..=2 {
            hy_idx.push((base + k).clamp(0, sh as isize - 1) as usize);
            hy_w.push(catmull_rom(frac - k as f32));
        }
    }

    // Vertical pass: dw x sh -> dw x dh (BGRA8)
    let mut dst = vec![255u8; dw * dh * 4];
    for dy in 0..dh {
        let t = dy * 4;
        let r0 = hy_idx[t] * dw * 3;
        let r1 = hy_idx[t + 1] * dw * 3;
        let r2 = hy_idx[t + 2] * dw * 3;
        let r3 = hy_idx[t + 3] * dw * 3;
        let w0 = hy_w[t];
        let w1 = hy_w[t + 1];
        let w2 = hy_w[t + 2];
        let w3 = hy_w[t + 3];
        let dst_row = dy * dw * 4;

        for dx in 0..dw {
            let c = dx * 3;
            let b = tmp[r0 + c] * w0 + tmp[r1 + c] * w1 + tmp[r2 + c] * w2 + tmp[r3 + c] * w3;
            let g = tmp[r0 + c + 1] * w0
                + tmp[r1 + c + 1] * w1
                + tmp[r2 + c + 1] * w2
                + tmp[r3 + c + 1] * w3;
            let r = tmp[r0 + c + 2] * w0
                + tmp[r1 + c + 2] * w1
                + tmp[r2 + c + 2] * w2
                + tmp[r3 + c + 2] * w3;

            let di = dst_row + dx * 4;
            dst[di] = b.round().clamp(0.0, 255.0) as u8;
            dst[di + 1] = g.round().clamp(0.0, 255.0) as u8;
            dst[di + 2] = r.round().clamp(0.0, 255.0) as u8;
            dst[di + 3] = 255;
        }
    }

    BgraImage {
        width: dw as u32,
        height: dh as u32,
        pixels: dst,
    }
}

struct BorderStats {
    median_bgra: [u8; 4],
    median_luma: u8,
    luma_spread: u8,
}

fn analyze_border(src: &BgraImage) -> BorderStats {
    let w = src.width as usize;
    let h = src.height as usize;
    let mut bs = Vec::with_capacity(64);
    let mut gs = Vec::with_capacity(64);
    let mut rs = Vec::with_capacity(64);
    let mut lumas = Vec::with_capacity(64);

    let mut push_px = |i: usize| {
        let b = src.pixels[i];
        let g = src.pixels[i + 1];
        let r = src.pixels[i + 2];
        bs.push(b);
        gs.push(g);
        rs.push(r);
        let y = ((r as u32 * 77 + g as u32 * 150 + b as u32 * 29) >> 8) as u8;
        lumas.push(y);
    };

    let step_x = (w / 16).max(1);
    for x in (0..w).step_by(step_x) {
        push_px(x * 4);
        push_px(((h - 1) * w + x) * 4);
    }
    let step_y = (h / 16).max(1);
    for y in (0..h).step_by(step_y) {
        push_px((y * w) * 4);
        push_px((y * w + (w - 1)) * 4);
    }

    if bs.is_empty() {
        return BorderStats {
            median_bgra: [255, 255, 255, 255],
            median_luma: 255,
            luma_spread: 0,
        };
    }

    bs.sort_unstable();
    gs.sort_unstable();
    rs.sort_unstable();
    lumas.sort_unstable();
    let mid = bs.len() / 2;
    let p10 = lumas[lumas.len() / 10];
    let p90 = lumas[(lumas.len() * 9) / 10];

    BorderStats {
        median_bgra: [bs[mid], gs[mid], rs[mid], 255],
        median_luma: lumas[mid],
        luma_spread: p90.saturating_sub(p10),
    }
}

fn add_edge_padding(src: &BgraImage, pad: u32) -> BgraImage {
    let sw = src.width as usize;
    let sh = src.height as usize;
    let p = pad as usize;
    let dw = sw + p * 2;
    let dh = sh + p * 2;
    let bg = analyze_border(src).median_bgra;

    let mut dst = Vec::with_capacity(dw * dh * 4);
    for _ in 0..(dw * dh) {
        dst.extend_from_slice(&bg);
    }

    for y in 0..sh {
        let src_row = &src.pixels[(y * sw * 4)..((y + 1) * sw * 4)];
        let dst_start = ((y + p) * dw + p) * 4;
        dst[dst_start..(dst_start + sw * 4)].copy_from_slice(src_row);
    }

    BgraImage {
        width: dw as u32,
        height: dh as u32,
        pixels: dst,
    }
}

/// Stroke-aware bright-text isolation for outlined video/game subtitles (both white and bright
/// yellow subtitles with black outlines over busy colorful backgrounds).
/// Keeps bright pixels sitting near a dark outline/shadow and renders them as crisp anti-aliased
/// black text on pure white paper (~1-2ms in RAM). Returns None if no plausible text is found.
pub fn isolate_bright_outlined_text(src: &BgraImage) -> Option<BgraImage> {
    let w = src.width as usize;
    let h = src.height as usize;
    if w < 16 || h < 16 {
        return None;
    }

    let n = w * h;
    let mut luma = vec![0u8; n];
    let mut sat = vec![0u8; n];
    let mut is_yellow = vec![false; n];

    for i in 0..n {
        let p = i * 4;
        let b = src.pixels[p] as u32;
        let g = src.pixels[p + 1] as u32;
        let r = src.pixels[p + 2] as u32;
        let y = (r * 77 + g * 150 + b * 29) >> 8;
        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        luma[i] = y as u8;
        sat[i] = (max_c - min_c) as u8;
        // Classic bright yellow movie/game subtitles (high R & G, low B)
        is_yellow[i] = r >= 195 && g >= 175 && b <= 145 && y >= 180;
    }

    // Fast separable 2D local-min luminance over radius R (covers upscaled bold letter interiors)
    let radius = ((h / 10).clamp(8, 20)) as isize;
    let mut h_min = vec![255u8; n];
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let x0 = (x as isize - radius).max(0) as usize;
            let x1 = (x as isize + radius).min(w as isize - 1) as usize;
            let mut m = 255u8;
            for xx in x0..=x1 {
                let v = luma[row + xx];
                if v < m {
                    m = v;
                    if m <= 40 {
                        break;
                    }
                }
            }
            h_min[row + x] = m;
        }
    }

    let mut out = vec![255u8; n * 4];
    let mut fg_pixels = 0usize;

    for y in 0..h {
        let y0 = (y as isize - radius).max(0) as usize;
        let y1 = (y as isize + radius).min(h as isize - 1) as usize;
        let row = y * w;
        for x in 0..w {
            let idx = row + x;
            let y_val = luma[idx];
            let s_val = sat[idx];
            let yellow = is_yellow[idx];

            // Fast reject: must be either bright neutral white OR bright yellow subtitle text
            if !yellow && (y_val < 175 || s_val > 95) {
                continue;
            }

            // Compute vertical min from horizontal mins (true 2D box minimum)
            let mut local_dark = 255u8;
            for yy in y0..=y1 {
                let v = h_min[yy * w + x];
                if v < local_dark {
                    local_dark = v;
                    if local_dark <= 50 {
                        break;
                    }
                }
            }

            // Must sit inside/adjacent to a dark outline or dark background
            if local_dark > 95 {
                continue;
            }

            let ink = if yellow {
                ((y_val as i32 - 170) * 255 / 55).clamp(0, 255)
            } else {
                let white_strength = ((y_val as i32 - 175) * 255 / 60).clamp(0, 255);
                let sat_penalty = if s_val > 45 {
                    ((95 - s_val as i32) * 255 / 50).clamp(0, 255)
                } else {
                    255
                };
                (white_strength * sat_penalty) / 255
            };

            if ink > 20 {
                let gray = (255 - ink) as u8;
                let p = idx * 4;
                out[p] = gray;
                out[p + 1] = gray;
                out[p + 2] = gray;
                out[p + 3] = 255;
                if ink > 120 {
                    fg_pixels += 1;
                }
            }
        }
    }

    // Sanity check: avoid returning empty or all-black frames
    let ratio = fg_pixels as f32 / n as f32;
    if !(0.002..=0.55).contains(&ratio) {
        return None;
    }

    Some(BgraImage {
        width: src.width,
        height: src.height,
        pixels: out,
    })
}
