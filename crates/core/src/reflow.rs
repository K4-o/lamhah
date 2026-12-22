#[derive(Debug, Clone, Copy)]
pub struct OcrRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone)]
pub struct OcrWordData {
    pub text: String,
    pub rect: OcrRect,
}

/// Reconstructs logical reading order for an RTL (Arabic) OCR line whose words were emitted
/// in visual Left-to-Right order by Windows.Media.Ocr.
/// Sorts words Right-to-Left by horizontal position while keeping contiguous LTR (English/number)
/// runs in Left-to-Right order.
pub fn order_rtl_line_words(words: &[OcrWordData]) -> String {
    if words.is_empty() {
        return String::new();
    }
    let mut sorted: Vec<&OcrWordData> = words
        .iter()
        .filter(|w| !w.text.trim().is_empty())
        .collect();
    // Sort Right-to-Left by horizontal center
    sorted.sort_by(|a, b| {
        let ca = a.rect.x + a.rect.width * 0.5;
        let cb = b.rect.x + b.rect.width * 0.5;
        cb.partial_cmp(&ca).unwrap_or(std::cmp::Ordering::Equal)
    });

    // Reverse any contiguous run of pure-LTR words (Latin/digits with zero Arabic letters)
    let is_ltr_token = |w: &OcrWordData| {
        let has_ar = w.text.chars().any(crate::lang::is_arabic_char);
        let has_ltr = w
            .text
            .chars()
            .any(|c| crate::lang::is_latin_letter(c) || c.is_ascii_digit());
        !has_ar && has_ltr
    };

    let mut i = 0;
    while i < sorted.len() {
        if is_ltr_token(sorted[i]) {
            let start = i;
            while i < sorted.len() && is_ltr_token(sorted[i]) {
                i += 1;
            }
            if i - start > 1 {
                sorted[start..i].reverse();
            }
        } else {
            i += 1;
        }
    }

    sorted
        .into_iter()
        .map(|w| w.text.trim())
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Debug, Clone)]
pub struct OcrLineData {
    pub text: String,
    pub rect: OcrRect,
}

fn is_bullet_or_list_start(s: &str) -> bool {
    let t = s.trim_start();
    if t.is_empty() {
        return false;
    }
    let prefixes = ["•", "▪", "◦", "●", "○", "‣", "- ", "* ", "— ", "– ", "►", "✓", "✔"];
    if prefixes.iter().any(|p| t.starts_with(p)) {
        return true;
    }
    // Check numbered lists like "1. ", "12) ", "(1) "
    let bytes = t.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() && i < 3 {
        i += 1;
    }
    if i > 0 && i + 1 < bytes.len() && matches!(bytes[i], b'.' | b')') && bytes[i + 1] == b' ' {
        return true;
    }
    false
}

fn ends_with_sentence_terminator(s: &str) -> bool {
    let t = s.trim_end();
    matches!(
        t.chars().last(),
        Some('.' | '!' | '?' | '؟' | ':' | ';' | '؛')
    )
}

fn should_strip_hyphen(prev: &str, curr: &str) -> bool {
    let prev_t = prev.trim_end();
    let curr_t = curr.trim_start();
    if !prev_t.ends_with('-') {
        return false;
    }
    let mut prev_chars = prev_t.chars().rev();
    let _dash = prev_chars.next();
    let before_dash = prev_chars.next();
    let first_curr = curr_t.chars().next();
    matches!(
        (before_dash, first_curr),
        (Some(b), Some(c)) if b.is_ascii_alphabetic() && c.is_ascii_lowercase()
    )
}

/// Geometry-aware smart reflow for OCR lines.
/// Joins soft-wrapped lines inside paragraphs while preserving real paragraph breaks,
/// headings, bullet lists, and repairing hyphenated English words across line wraps.
pub fn reflow_lines(lines: &[OcrLineData], smart_reflow: bool) -> String {
    let mut clean: Vec<OcrLineData> = lines
        .iter()
        .filter_map(|l| {
            let trimmed = l.text.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(OcrLineData {
                    text: trimmed.to_string(),
                    rect: l.rect,
                })
            }
        })
        .collect();

    if clean.is_empty() {
        return String::new();
    }

    if !smart_reflow || clean.len() == 1 {
        return clean
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
    }

    // Compute median line height
    let mut heights: Vec<f32> = clean
        .iter()
        .map(|l| l.rect.height.max(1.0))
        .collect();
    heights.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let median_h = heights[heights.len() / 2];

    // Detect if the overall block is predominantly Arabic (RTL)
    let all_sample: String = clean.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(" ");
    let is_rtl_block = crate::lang::detect_is_arabic(&all_sample);

    // Sort in reading order: top-to-bottom; lines on nearly same baseline sorted by script direction
    clean.sort_by(|a, b| {
        let dy = a.rect.y - b.rect.y;
        if dy.abs() < median_h * 0.45 {
            if is_rtl_block {
                b.rect
                    .x
                    .partial_cmp(&a.rect.x)
                    .unwrap_or(std::cmp::Ordering::Equal)
            } else {
                a.rect
                    .x
                    .partial_cmp(&b.rect.x)
                    .unwrap_or(std::cmp::Ordering::Equal)
            }
        } else {
            dy.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
        }
    });

    let min_x = clean
        .iter()
        .map(|l| l.rect.x)
        .fold(f32::INFINITY, f32::min);
    let max_right = clean
        .iter()
        .map(|l| l.rect.x + l.rect.width)
        .fold(0.0_f32, f32::max);
    let block_width = (max_right - min_x).max(1.0);

    let mut result = String::with_capacity(
        clean.iter().map(|l| l.text.len() + 2).sum(),
    );
    result.push_str(&clean[0].text);

    for pair in clean.windows(2) {
        let prev = &pair[0];
        let curr = &pair[1];

        let prev_bottom = prev.rect.y + prev.rect.height;
        let gap_y = curr.rect.y - prev_bottom;
        let avg_h = ((prev.rect.height + curr.rect.height) * 0.5).max(median_h);

        let same_row = (curr.rect.y - prev.rect.y).abs() < avg_h * 0.45;
        let large_vertical_gap = gap_y > avg_h * 0.65;
        let list_start = is_bullet_or_list_start(&curr.text);
        let prev_is_short_line = if is_rtl_block {
            (prev.rect.x - min_x) / block_width > 0.22
        } else {
            ((prev.rect.x + prev.rect.width - min_x) / block_width) < 0.78
        };
        let prev_ended_sentence = ends_with_sentence_terminator(&prev.text);

        // Strong font size jump (e.g., heading -> body text)
        let size_jump = (prev.rect.height / curr.rect.height.max(1.0) > 1.35)
            || (curr.rect.height / prev.rect.height.max(1.0) > 1.35);

        if same_row {
            result.push(' ');
            result.push_str(&curr.text);
        } else if large_vertical_gap {
            result.push_str("\n\n");
            result.push_str(&curr.text);
        } else if list_start || size_jump || (prev_ended_sentence && prev_is_short_line) {
            result.push('\n');
            result.push_str(&curr.text);
        } else if should_strip_hyphen(&prev.text, &curr.text) {
            if result.ends_with('-') {
                result.pop();
            }
            result.push_str(&curr.text);
        } else {
            result.push(' ');
            result.push_str(&curr.text);
        }
    }

    normalize_whitespace(&result)
}

fn normalize_whitespace(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = false;
    for ch in s.chars() {
        if ch == ' ' || ch == '\t' {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, x: f32, y: f32, w: f32, h: f32) -> OcrLineData {
        OcrLineData {
            text: text.to_string(),
            rect: OcrRect {
                x,
                y,
                width: w,
                height: h,
            },
        }
    }

    #[test]
    fn merges_wrapped_pdf_paragraph_and_repairs_hyphen() {
        let lines = vec![
            line("This is a very long para-", 10.0, 10.0, 400.0, 20.0),
            line("graph wrapped across multiple", 10.0, 34.0, 390.0, 20.0),
            line("lines in a PDF document.", 10.0, 58.0, 220.0, 20.0),
            line("Second paragraph starts here.", 10.0, 100.0, 250.0, 20.0),
        ];
        let out = reflow_lines(&lines, true);
        assert_eq!(
            out,
            "This is a very long paragraph wrapped across multiple lines in a PDF document.\n\nSecond paragraph starts here."
        );
    }

    #[test]
    fn preserves_bullets_and_headings() {
        let lines = vec![
            line("Features", 10.0, 10.0, 140.0, 32.0),
            line("• Fast screen capture", 10.0, 48.0, 260.0, 18.0),
            line("• Native Arabic RTL", 10.0, 70.0, 250.0, 18.0),
        ];
        let out = reflow_lines(&lines, true);
        assert_eq!(out, "Features\n• Fast screen capture\n• Native Arabic RTL");
    }

    #[test]
    fn preserves_raw_lines_when_reflow_disabled() {
        let lines = vec![
            line("Line one", 0.0, 0.0, 100.0, 20.0),
            line("Line two", 0.0, 22.0, 100.0, 20.0),
        ];
        assert_eq!(reflow_lines(&lines, false), "Line one\nLine two");
    }

    #[test]
    fn orders_rtl_arabic_and_mixed_english_words_correctly() {
        let w = |text: &str, x: f32| OcrWordData {
            text: text.to_string(),
            rect: OcrRect {
                x,
                y: 10.0,
                width: 40.0,
                height: 20.0,
            },
        };
        // Visual LTR positions of "مرحبا بك في Windows 10 اليوم"
        let words = vec![
            w("اليوم", 100.0),
            w("Windows", 200.0),
            w("10", 260.0),
            w("في", 330.0),
            w("بك", 390.0),
            w("مرحبا", 450.0),
        ];
        assert_eq!(order_rtl_line_words(&words), "مرحبا بك في Windows 10 اليوم");
    }
}
