#[cfg(debug_assertions)]
pub mod qa_bench {
    use crate::capture::{self, BgraImage};
    use crate::ocr;
    use crate::util::to_wide;
    use std::time::Instant;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{COLORREF, RECT};
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, DrawTextW,
        SelectObject, SetBkMode, SetTextColor, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
        CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS,
        DT_LEFT, DT_RTLREADING, DT_SINGLELINE, DT_TOP, DT_WORDBREAK, FF_DONTCARE,
        OUT_DEFAULT_PRECIS, TRANSPARENT,
    };

    struct Case {
        name: &'static str,
        text: &'static str,
        font: &'static str,
        px_size: i32,
        weight: i32,
        bg_bgr: u32,
        fg_bgr: u32,
        rtl: bool,
        tight_pad: i32,
        multiline: bool,
        outlined_video: bool,
    }

    fn render_case(c: &Case) -> BgraImage {
        let w = if c.multiline { 460 } else { 520 };
        let h = if c.multiline {
            130
        } else {
            (c.px_size + c.tight_pad * 2 + 6).max(20)
        };

        unsafe {
            let hdc = CreateCompatibleDC(None);
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let hbm = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
            let old_bm = SelectObject(hdc, hbm);

            let len = (w * h * 4) as usize;
            let raw = std::slice::from_raw_parts_mut(bits as *mut u8, len);

            let bg_r = (c.bg_bgr & 0xFF) as u8;
            let bg_g = ((c.bg_bgr >> 8) & 0xFF) as u8;
            let bg_b = ((c.bg_bgr >> 16) & 0xFF) as u8;

            if c.outlined_video {
                // Busy multicolored gradient + stripes simulating video/game background
                for y in 0..h as usize {
                    for x in 0..w as usize {
                        let i = (y * w as usize + x) * 4;
                        raw[i] = ((x * 3 + y * 5) % 150 + 30) as u8;
                        raw[i + 1] = ((x * 2 + y * 7) % 140 + 40) as u8;
                        raw[i + 2] = ((x * 5 + y * 2) % 160 + 50) as u8;
                        raw[i + 3] = 255;
                    }
                }
            } else {
                for chunk in raw.chunks_exact_mut(4) {
                    chunk[0] = bg_b;
                    chunk[1] = bg_g;
                    chunk[2] = bg_r;
                    chunk[3] = 255;
                }
            }

            let face = to_wide(c.font);
            let font = CreateFontW(
                -c.px_size,
                0,
                0,
                0,
                c.weight,
                0,
                0,
                0,
                DEFAULT_CHARSET.0 as u32,
                OUT_DEFAULT_PRECIS.0 as u32,
                CLIP_DEFAULT_PRECIS.0 as u32,
                CLEARTYPE_QUALITY.0 as u32,
                (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
                PCWSTR(face.as_ptr()),
            );
            let old_font = SelectObject(hdc, font);
            SetBkMode(hdc, TRANSPARENT);

            let mut wide = to_wide(c.text);
            let wlen = wide.len().saturating_sub(1);
            let mut flags = if c.multiline {
                DT_LEFT | DT_TOP | DT_WORDBREAK
            } else {
                DT_LEFT | DT_TOP | DT_SINGLELINE
            };
            if c.rtl {
                flags |= DT_RTLREADING;
            }

            if c.outlined_video {
                // Draw thick black outline around white text
                SetTextColor(hdc, COLORREF(0x00_08_08_08));
                for dy in -2..=2 {
                    for dx in -2..=2 {
                        if dx * dx + dy * dy <= 5 {
                            let mut rc = RECT {
                                left: c.tight_pad + 12 + dx,
                                top: c.tight_pad + dy,
                                right: w - 8 + dx,
                                bottom: h + dy,
                            };
                            let _ = DrawTextW(hdc, &mut wide[..wlen], &mut rc, flags);
                        }
                    }
                }
            }

            SetTextColor(hdc, COLORREF(c.fg_bgr));
            let mut rc = RECT {
                left: c.tight_pad + 12,
                top: c.tight_pad,
                right: w - 8,
                bottom: h,
            };
            let _ = DrawTextW(hdc, &mut wide[..wlen], &mut rc, flags);

            let mut pixels = vec![0u8; len];
            pixels.copy_from_slice(raw);
            for chunk in pixels.chunks_exact_mut(4) {
                chunk[3] = 255;
            }

            let _ = SelectObject(hdc, old_font);
            let _ = DeleteObject(font);
            let _ = SelectObject(hdc, old_bm);
            let _ = DeleteObject(hbm);
            let _ = DeleteDC(hdc);

            BgraImage {
                width: w as u32,
                height: h as u32,
                pixels,
            }
        }
    }

    pub fn run() -> i32 {
        let g_sentence = "going google language getting big tag egg good program sign change";
        let cases = [
            // 1-6: User's specific lowercase 'g' -> 'a' stress tests across fonts, sizes, light/dark, tight crop!
            Case { name: "g-test Segoe 11px Light", text: g_sentence, font: "Segoe UI", px_size: 11, weight: 400, bg_bgr: 0xFFFFFF, fg_bgr: 0x111111, rtl: false, tight_pad: 4, multiline: false, outlined_video: false },
            Case { name: "g-test Segoe 12px Light", text: g_sentence, font: "Segoe UI", px_size: 12, weight: 400, bg_bgr: 0xFFFFFF, fg_bgr: 0x111111, rtl: false, tight_pad: 4, multiline: false, outlined_video: false },
            Case { name: "g-test Segoe 13px Dark", text: g_sentence, font: "Segoe UI", px_size: 13, weight: 400, bg_bgr: 0x1E1E1E, fg_bgr: 0xE5E5E5, rtl: false, tight_pad: 4, multiline: false, outlined_video: false },
            Case { name: "g-test Segoe 11px Dark", text: g_sentence, font: "Segoe UI", px_size: 11, weight: 400, bg_bgr: 0x1A1D24, fg_bgr: 0xD4D8E0, rtl: false, tight_pad: 3, multiline: false, outlined_video: false },
            Case { name: "g-test Arial 12px Light", text: g_sentence, font: "Arial", px_size: 12, weight: 400, bg_bgr: 0xFFFFFF, fg_bgr: 0x111111, rtl: false, tight_pad: 4, multiline: false, outlined_video: false },
            Case { name: "g-test Calibri 13px Light", text: g_sentence, font: "Calibri", px_size: 13, weight: 400, bg_bgr: 0xFFFFFF, fg_bgr: 0x111111, rtl: false, tight_pad: 4, multiline: false, outlined_video: false },
            Case { name: "g-test Consolas 12px Dark", text: "debug log flag config string arg", font: "Consolas", px_size: 12, weight: 400, bg_bgr: 0x1E1E1E, fg_bgr: 0xD4D4D4, rtl: false, tight_pad: 4, multiline: false, outlined_video: false },
            Case { name: "g-test TightCrop 14px", text: "going big language tag egg", font: "Segoe UI", px_size: 14, weight: 400, bg_bgr: 0xFFFFFF, fg_bgr: 0x111111, rtl: false, tight_pad: 1, multiline: false, outlined_video: false },
            // 9-11: Low contrast & dark UI
            Case { name: "LowContrast Gray on White 14px", text: "settings configuration toggle", font: "Segoe UI", px_size: 14, weight: 400, bg_bgr: 0xFFFFFF, fg_bgr: 0x8A8A8A, rtl: false, tight_pad: 6, multiline: false, outlined_video: false },
            Case { name: "LowContrast Muted on Dark 14px", text: "settings configuration toggle", font: "Segoe UI", px_size: 14, weight: 400, bg_bgr: 0x241D1A, fg_bgr: 0x9B8A7C, rtl: false, tight_pad: 6, multiline: false, outlined_video: false },
            Case { name: "Normal 18px Bold Light", text: "Instant translation with zero lag", font: "Segoe UI", px_size: 18, weight: 600, bg_bgr: 0xFFFFFF, fg_bgr: 0x0F172A, rtl: false, tight_pad: 8, multiline: false, outlined_video: false },
            // 12-13: Single short words & symbols
            Case { name: "Single word 'go' 16px", text: "go", font: "Segoe UI", px_size: 16, weight: 500, bg_bgr: 0xFFFFFF, fg_bgr: 0x111111, rtl: false, tight_pad: 6, multiline: false, outlined_video: false },
            Case { name: "Single word 'game' 14px Dark", text: "game", font: "Segoe UI", px_size: 14, weight: 500, bg_bgr: 0x181818, fg_bgr: 0xF0F0F0, rtl: false, tight_pad: 6, multiline: false, outlined_video: false },
            // 14-15: Outlined video subtitles (white & yellow)
            Case { name: "Video White+Stroke 24px", text: "going to everyone right now", font: "Arial", px_size: 24, weight: 700, bg_bgr: 0, fg_bgr: 0xFFFFFF, rtl: false, tight_pad: 12, multiline: false, outlined_video: true },
            Case { name: "Video Yellow+Stroke 24px", text: "big language change today", font: "Arial", px_size: 24, weight: 700, bg_bgr: 0, fg_bgr: 0x20E8FF, rtl: false, tight_pad: 12, multiline: false, outlined_video: true },
            // 16-18: Arabic light, dark, small, mixed
            Case { name: "Arabic 16px Light", text: "برنامج لمحة للترجمة الفورية السريعة", font: "Segoe UI", px_size: 16, weight: 400, bg_bgr: 0xFFFFFF, fg_bgr: 0x111111, rtl: true, tight_pad: 8, multiline: false, outlined_video: false },
            Case { name: "Arabic 14px Dark", text: "مرحبا بك في نظام الترجمة الذكي", font: "Segoe UI", px_size: 14, weight: 400, bg_bgr: 0x1E1E1E, fg_bgr: 0xF1F5F9, rtl: true, tight_pad: 8, multiline: false, outlined_video: false },
            Case { name: "Arabic+EN Mixed 18px", text: "مرحبا بك في Windows 10 اليوم", font: "Segoe UI", px_size: 18, weight: 400, bg_bgr: 0xFFFFFF, fg_bgr: 0x111111, rtl: true, tight_pad: 8, multiline: false, outlined_video: false },
            // 19: Multiline wrapped PDF paragraph
            Case { name: "Multiline PDF Reflow 15px", text: "This is a long para-\ngraph that wraps cleanly across lines in a document.", font: "Segoe UI", px_size: 15, weight: 400, bg_bgr: 0xFFFFFF, fg_bgr: 0x111111, rtl: false, tight_pad: 8, multiline: true, outlined_video: false },
        ];

        println!("================ LAMHAH QA OCR BENCHMARK ================");
        let mut exact_pass = 0usize;
        let mut total_ms = 0u128;

        for (idx, c) in cases.iter().enumerate() {
            let raw = render_case(c);
            let t0 = Instant::now();
            let prep = capture::preprocess_for_ocr(raw);
            let res = ocr::recognize_in_ram(&prep, true);
            let ms = t0.elapsed().as_millis();
            total_ms += ms;

            let expected_norm = c.text.replace("-\n", "").replace('\n', " ");
            match res {
                Ok(out) => {
                    let ok = out.text.trim() == expected_norm.trim();
                    if ok {
                        exact_pass += 1;
                    }
                    let tag = if ok { "EXACT" } else { "DIFF " };
                    println!(
                        "[{:02}] {} ({:3}ms) {:32} | got: {:?}",
                        idx + 1,
                        tag,
                        ms,
                        c.name,
                        out.text
                    );
                    if !ok {
                        println!("      expected: {:?}", expected_norm);
                    }
                }
                Err(e) => {
                    println!(
                        "[{:02}] FAIL  ({:3}ms) {:32} | err: {}",
                        idx + 1,
                        ms,
                        c.name,
                        e
                    );
                }
            }
        }

        // Also test blank white image edge case (must return graceful Err, not crash)
        let blank = BgraImage {
            width: 120,
            height: 60,
            pixels: vec![255u8; 120 * 60 * 4],
        };
        let prep_blank = capture::preprocess_for_ocr(blank);
        let blank_res = ocr::recognize_in_ram(&prep_blank, true);
        println!(
            "[20] Blank image graceful error: {}",
            if blank_res.is_err() { "PASS" } else { "UNEXPECTED_OK" }
        );

        println!("---------------------------------------------------------");
        println!(
            "EXACT MATCH: {}/{} | Avg OCR latency: {}ms",
            exact_pass,
            cases.len(),
            total_ms / cases.len() as u128
        );
        0
    }
}
