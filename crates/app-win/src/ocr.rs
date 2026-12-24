use crate::capture::{
    clean_ruled_paper_and_ink, has_horizontal_ruled_lines, isolate_bright_outlined_text, BgraImage,
};
use lamhah_core::lang::{ocr_candidate_score, ocr_looks_noisy, should_try_secondary_ocr};
use lamhah_core::reflow::{order_rtl_line_words, reflow_lines, OcrLineData, OcrRect, OcrWordData};
use std::cell::Cell;
use std::ptr;
use windows::core::Interface;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::Buffer;
use windows::Win32::System::WinRT::{IBufferByteAccess, RoInitialize, RO_INIT_MULTITHREADED};

thread_local! {
    static WINRT_INITIALIZED: Cell<bool> = const { Cell::new(false) };
}

fn ensure_winrt_init() {
    WINRT_INITIALIZED.with(|flag| {
        if !flag.get() {
            unsafe {
                let _ = RoInitialize(RO_INIT_MULTITHREADED);
            }
            flag.set(true);
        }
    });
}

#[derive(Debug, Clone)]
pub struct OcrOutput {
    pub text: String,
    pub used_language: String,
}

struct InstalledEngines {
    primary: Option<(OcrEngine, String)>,
    arabic: Option<(OcrEngine, String)>,
    /// Additional installed Windows OCR languages (e.g. Korean ko-KR, Japanese ja-JP, Chinese zh-*, Russian ru-RU)
    /// Tried ONLY as fallback when primary EN & AR return empty/noisy output (0ms overhead on normal EN/AR).
    extras: Vec<(OcrEngine, String)>,
}

fn find_installed_engines() -> Result<InstalledEngines, String> {
    let langs = OcrEngine::AvailableRecognizerLanguages()
        .map_err(|e| format!("فشل استعلام لغات OCR في ويندوز: {}", e.message()))?;

    let mut en_lang: Option<(Language, String)> = None;
    let mut latin_fallback: Option<(Language, String)> = None;
    let mut ar_lang: Option<(Language, String)> = None;
    let mut extra_langs: Vec<(Language, String)> = Vec::new();

    let count = langs.Size().unwrap_or(0);
    for i in 0..count {
        if let Ok(lang) = langs.GetAt(i) {
            let tag = lang.LanguageTag().map(|s| s.to_string()).unwrap_or_default();
            let lower = tag.to_ascii_lowercase();

            if lower.starts_with("en") && en_lang.is_none() {
                en_lang = Some((lang, tag));
            } else if lower.starts_with("ar") && ar_lang.is_none() {
                ar_lang = Some((lang, tag));
            } else if latin_fallback.is_none()
                && (lower.starts_with("fr")
                    || lower.starts_with("de")
                    || lower.starts_with("es")
                    || lower.starts_with("it")
                    || lower.starts_with("pt")
                    || lower.starts_with("nl")
                    || lower.starts_with("tr"))
            {
                latin_fallback = Some((lang, tag));
            } else if !lower.starts_with("en") && !lower.starts_with("ar") {
                extra_langs.push((lang, tag));
            }
        }
    }

    let primary_pair = en_lang.or(latin_fallback);
    let primary = primary_pair.and_then(|(lang, tag)| {
        OcrEngine::TryCreateFromLanguage(&lang).ok().map(|e| (e, tag))
    });
    let arabic = ar_lang.and_then(|(lang, tag)| {
        OcrEngine::TryCreateFromLanguage(&lang).ok().map(|e| (e, tag))
    });
    let extras: Vec<(OcrEngine, String)> = extra_langs
        .into_iter()
        .filter_map(|(lang, tag)| {
            OcrEngine::TryCreateFromLanguage(&lang).ok().map(|e| (e, tag))
        })
        .collect();

    // Fallback to user profile engine if nothing matched
    if primary.is_none() && arabic.is_none() && extras.is_empty() {
        if let Ok(eng) = OcrEngine::TryCreateFromUserProfileLanguages() {
            let tag = eng
                .RecognizerLanguage()
                .ok()
                .and_then(|l| l.LanguageTag().ok())
                .map(|s| s.to_string())
                .unwrap_or_else(|| "profile".to_string());
            return Ok(InstalledEngines {
                primary: Some((eng, tag)),
                arabic: None,
                extras: Vec::new(),
            });
        }
    }

    Ok(InstalledEngines {
        primary,
        arabic,
        extras,
    })
}

fn create_software_bitmap(img: &BgraImage) -> Result<SoftwareBitmap, String> {
    let byte_len = img.pixels.len() as u32;
    let buffer = Buffer::Create(byte_len).map_err(|e| format!("Buffer::Create: {}", e.message()))?;
    buffer
        .SetLength(byte_len)
        .map_err(|e| format!("Buffer::SetLength: {}", e.message()))?;

    let byte_access: IBufferByteAccess = buffer
        .cast()
        .map_err(|e| format!("IBufferByteAccess cast: {}", e.message()))?;

    unsafe {
        let dst = byte_access
            .Buffer()
            .map_err(|e| format!("IBufferByteAccess::Buffer: {}", e.message()))?;
        ptr::copy_nonoverlapping(img.pixels.as_ptr(), dst, img.pixels.len());
    }

    SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
        &buffer,
        BitmapPixelFormat::Bgra8,
        img.width as i32,
        img.height as i32,
        BitmapAlphaMode::Premultiplied,
    )
    .map_err(|e| format!("SoftwareBitmap creation failed: {}", e.message()))
}

fn run_engine(
    engine: &OcrEngine,
    bitmap: &SoftwareBitmap,
    is_rtl_lang: bool,
) -> Result<Vec<OcrLineData>, String> {
    let result = engine
        .RecognizeAsync(bitmap)
        .map_err(|e| format!("RecognizeAsync: {}", e.message()))?
        .get()
        .map_err(|e| format!("OCR wait failed: {}", e.message()))?;

    let lines_view = result
        .Lines()
        .map_err(|e| format!("OcrResult::Lines: {}", e.message()))?;
    let line_count = lines_view.Size().unwrap_or(0);
    let mut lines = Vec::with_capacity(line_count as usize);

    for i in 0..line_count {
        let Ok(line) = lines_view.GetAt(i) else {
            continue;
        };
        let raw_text = line.Text().map(|s| s.to_string()).unwrap_or_default();
        if raw_text.trim().is_empty() {
            continue;
        }

        // Compute tight bounding box by unioning word rects (and collect words for RTL ordering)
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_r = 0.0_f32;
        let mut max_b = 0.0_f32;
        let mut word_items = Vec::new();

        if let Ok(words) = line.Words() {
            let wc = words.Size().unwrap_or(0);
            for w in 0..wc {
                if let Ok(word) = words.GetAt(w) {
                    if let Ok(rc) = word.BoundingRect() {
                        min_x = min_x.min(rc.X);
                        min_y = min_y.min(rc.Y);
                        max_r = max_r.max(rc.X + rc.Width);
                        max_b = max_b.max(rc.Y + rc.Height);
                        if is_rtl_lang {
                            if let Ok(wt) = word.Text() {
                                word_items.push(OcrWordData {
                                    text: wt.to_string(),
                                    rect: OcrRect {
                                        x: rc.X,
                                        y: rc.Y,
                                        width: rc.Width,
                                        height: rc.Height,
                                    },
                                });
                            }
                        }
                    }
                }
            }
        }

        // Windows.Media.Ocr emits line.Text() in visual Left-to-Right order even for Arabic!
        // Reconstruct proper Right-to-Left reading order using word BoundingRects.
        let text = if is_rtl_lang && !word_items.is_empty() {
            order_rtl_line_words(&word_items)
        } else {
            raw_text
        };

        let rect = if min_x.is_finite() && min_y.is_finite() {
            OcrRect {
                x: min_x,
                y: min_y,
                width: (max_r - min_x).max(1.0),
                height: (max_b - min_y).max(1.0),
            }
        } else {
            OcrRect {
                x: 0.0,
                y: (i as f32) * 24.0,
                width: 100.0,
                height: 20.0,
            }
        };

        lines.push(OcrLineData { text, rect });
    }

    Ok(lines)
}

/// Returns installed Windows OCR language tags (e.g. ["ar-SA", "en-GB"]) for Settings/About diagnostics.
pub fn list_installed_ocr_languages() -> Vec<String> {
    ensure_winrt_init();
    let Ok(langs) = OcrEngine::AvailableRecognizerLanguages() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let count = langs.Size().unwrap_or(0);
    for i in 0..count {
        if let Ok(lang) = langs.GetAt(i) {
            if let Ok(tag) = lang.LanguageTag() {
                out.push(tag.to_string());
            }
        }
    }
    out
}

/// Runs native local Windows OCR in RAM with Dual-Pass EN/AR auto-detection,
/// smart reflow, and a zero-overhead contrast-isolation fallback for outlined video subtitles.
pub fn recognize_in_ram(img: &BgraImage, smart_reflow: bool) -> Result<OcrOutput, String> {
    ensure_winrt_init();

    let engines = find_installed_engines()?;
    if engines.primary.is_none() && engines.arabic.is_none() && engines.extras.is_empty() {
        return Err(
            "لا توجد حزم لغة قراءة نصوص (OCR) مثبّتة في ويندوز.\nأضف اللغة الإنجليزية أو العربية من: إعدادات ويندوز ← الوقت واللغة ← اللغة."
                .to_string(),
        );
    }

    let (mut best_text, mut best_tag, mut best_score) =
        recognize_bitmap_dual_pass(img, &engines, smart_reflow)?;

    // Zero-overhead fallbacks: ONLY run when first OCR returned empty/noisy text OR ruled notebook lines are detected
    let initial_noisy = ocr_looks_noisy(&best_text);
    let ruled_paper = has_horizontal_ruled_lines(img);

    if initial_noisy {
        if let Some(isolated) = isolate_bright_outlined_text(img) {
            if let Ok((iso_text, iso_tag, iso_score)) =
                recognize_bitmap_dual_pass(&isolated, &engines, smart_reflow)
            {
                let iso_clean = !iso_text.trim().is_empty() && !ocr_looks_noisy(&iso_text);
                if !iso_text.trim().is_empty()
                    && (iso_score > best_score || (ocr_looks_noisy(&best_text) && iso_clean))
                {
                    best_text = iso_text;
                    best_tag = iso_tag;
                    best_score = iso_score;
                }
            }
            drop(isolated);
        }
    }

    if initial_noisy || ruled_paper {
        if let Some(cleaned) = clean_ruled_paper_and_ink(img) {
            if let Ok((cln_text, cln_tag, cln_score)) =
                recognize_bitmap_dual_pass(&cleaned, &engines, smart_reflow)
            {
                let cln_clean = !cln_text.trim().is_empty() && !ocr_looks_noisy(&cln_text);
                if !cln_text.trim().is_empty()
                    && (cln_score > best_score || (ocr_looks_noisy(&best_text) && cln_clean))
                {
                    best_text = cln_text;
                    best_tag = cln_tag;
                    best_score = cln_score;
                }
            }
            drop(cleaned);
        }
    }

    let _ = best_score;
    if best_text.trim().is_empty() {
        return Err("لم يُعثر على نص واضح داخل المنطقة المحددة".to_string());
    }

    Ok(OcrOutput {
        text: best_text,
        used_language: best_tag,
    })
}

fn recognize_bitmap_dual_pass(
    img: &BgraImage,
    engines: &InstalledEngines,
    smart_reflow: bool,
) -> Result<(String, String, f32), String> {
    let bitmap = create_software_bitmap(img)?;

    let mut best_text = String::new();
    let mut best_tag = String::new();
    let mut best_score = -1.0_f32;

    if let Some((eng, tag)) = &engines.primary {
        let is_ar_eng = tag.to_ascii_lowercase().starts_with("ar");
        if let Ok(lines) = run_engine(eng, &bitmap, is_ar_eng) {
            let joined = reflow_lines(&lines, smart_reflow);
            let score = ocr_candidate_score(&joined, is_ar_eng);
            best_text = joined;
            best_tag = tag.clone();
            best_score = score;
        }
    }

    // Dual-pass: if primary EN result is empty, low-confidence, or looks noisy (e.g. Arabic misread by EN), run Arabic OCR too!
    let need_secondary =
        engines.primary.is_none() || should_try_secondary_ocr(&best_text) || ocr_looks_noisy(&best_text);
    if need_secondary {
        if let Some((ar_eng, ar_tag)) = &engines.arabic {
            if let Ok(ar_lines) = run_engine(ar_eng, &bitmap, true) {
                let ar_joined = reflow_lines(&ar_lines, smart_reflow);
                let ar_score = ocr_candidate_score(&ar_joined, true);
                if ar_score > best_score && !ar_joined.trim().is_empty() {
                    best_text = ar_joined;
                    best_tag = ar_tag.clone();
                    best_score = ar_score;
                }
            }
        }
    }

    // Extra installed Windows OCR languages (e.g. Korean ko-KR, Japanese ja-JP, Chinese zh-*, Russian ru-RU):
    // ONLY tried if EN & AR still look weak/noisy (0ms overhead on normal EN/AR!).
    if !engines.extras.is_empty()
        && (best_text.trim().is_empty() || best_score < 8.0 || ocr_looks_noisy(&best_text))
    {
        for (ex_eng, ex_tag) in &engines.extras {
            if let Ok(ex_lines) = run_engine(ex_eng, &bitmap, false) {
                let ex_joined = reflow_lines(&ex_lines, smart_reflow);
                let ex_score = ocr_candidate_score(&ex_joined, false);
                if ex_score > best_score && !ex_joined.trim().is_empty() {
                    best_text = ex_joined;
                    best_tag = ex_tag.clone();
                    best_score = ex_score;
                }
            }
        }
    }

    drop(bitmap);
    Ok((best_text, best_tag, best_score))
}
