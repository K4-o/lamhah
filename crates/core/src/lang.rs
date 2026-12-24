use crate::config::TargetMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lang {
    Auto,
    Arabic,
    English,
}

impl Lang {
    pub fn code(&self) -> &'static str {
        match self {
            Lang::Auto => "auto",
            Lang::Arabic => "ar",
            Lang::English => "en",
        }
    }

    pub fn badge(&self) -> &'static str {
        match self {
            Lang::Auto => "AUTO",
            Lang::Arabic => "AR",
            Lang::English => "EN",
        }
    }

    pub fn display_ar(&self) -> &'static str {
        match self {
            Lang::Auto => "تلقائي",
            Lang::Arabic => "العربية",
            Lang::English => "الإنجليزية",
        }
    }

    pub fn is_rtl(&self) -> bool {
        matches!(self, Lang::Arabic)
    }

    pub fn flipped_target(&self) -> Lang {
        match self {
            Lang::Arabic => Lang::English,
            _ => Lang::Arabic,
        }
    }
}

pub fn is_arabic_char(c: char) -> bool {
    matches!(
        c,
        '\u{0600}'..='\u{06FF}'
            | '\u{0750}'..='\u{077F}'
            | '\u{08A0}'..='\u{08FF}'
            | '\u{FB50}'..='\u{FDFF}'
            | '\u{FE70}'..='\u{FEFF}'
    )
}

pub fn is_latin_letter(c: char) -> bool {
    c.is_ascii_alphabetic() || matches!(c, '\u{00C0}'..='\u{024F}')
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ScriptCounts {
    pub arabic: usize,
    pub latin: usize,
    pub other_alpha: usize,
    pub digits: usize,
    pub total_non_ws: usize,
}

pub fn analyze_scripts(text: &str) -> ScriptCounts {
    let mut counts = ScriptCounts::default();
    for c in text.chars() {
        if c.is_whitespace() {
            continue;
        }
        counts.total_non_ws += 1;
        if is_arabic_char(c) {
            counts.arabic += 1;
        } else if is_latin_letter(c) {
            counts.latin += 1;
        } else if c.is_ascii_digit() || ('\u{0660}'..='\u{0669}').contains(&c) {
            counts.digits += 1;
        } else if c.is_alphabetic() {
            counts.other_alpha += 1;
        }
    }
    counts
}

/// Returns true if the text is predominantly Arabic script.
pub fn detect_is_arabic(text: &str) -> bool {
    let c = analyze_scripts(text);
    let total_letters = c.arabic + c.latin + c.other_alpha;
    if total_letters == 0 {
        return false;
    }
    if total_letters <= 2 {
        return c.arabic >= 1 && c.arabic >= c.latin;
    }
    (c.arabic as f32) / (total_letters as f32) >= 0.40
}

/// Resolves (source_hint, target_lang) according to user TargetMode or manual override.
pub fn resolve_languages(
    text: &str,
    mode: TargetMode,
    forced_target: Option<Lang>,
) -> (Lang, Lang) {
    let is_ar = detect_is_arabic(text);
    let source_hint = if is_ar { Lang::Arabic } else { Lang::Auto };

    if let Some(target) = forced_target {
        return (source_hint, target);
    }

    let target = match mode {
        TargetMode::AutoSmart => {
            if is_ar {
                Lang::English
            } else {
                Lang::Arabic
            }
        }
        TargetMode::Arabic => Lang::Arabic,
        TargetMode::English => Lang::English,
    };

    (source_hint, target)
}

/// Detects whether an OCR output looks garbled/noisy (e.g. Windows OCR choking on outlined
/// video/game subtitles like "•eæVeryone" over a busy colorful background).
/// Returns false for clean normal text so normal websites/PDFs incur 0ms overhead.
pub fn ocr_looks_noisy(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return true;
    }

    let c = analyze_scripts(trimmed);
    if c.total_non_ws == 0 {
        return true;
    }

    let alnum = c.arabic + c.latin + c.other_alpha + c.digits;
    let alpha_ratio = alnum as f32 / c.total_non_ws as f32;
    if alpha_ratio < 0.72 {
        return true;
    }

    // Check for classic Windows OCR noise artifacts on outlined/busy backgrounds
    let suspicious_artifact = trimmed.chars().any(|ch| {
        matches!(
            ch,
            '•' | '·'
                | '°'
                | '™'
                | '®'
                | '§'
                | '¶'
                | '¬'
                | '¦'
                | '¤'
                | '¢'
                | '£'
                | '¥'
                | '■'
                | '▪'
                | '□'
                | 'æ'
                | 'Æ'
                | 'œ'
                | 'Œ'
                | 'ø'
                | 'Ø'
                | 'ß'
                | 'ð'
                | 'þ'
                | '~'
                | '^'
                | '|'
                | '—'
        )
    });
    if suspicious_artifact {
        return true;
    }

    // Stray slash/dot glued between words (e.g. "going.to", "language/change" from noisy outline)
    let chars_vec: Vec<char> = trimmed.chars().collect();
    let glued_slash = chars_vec
        .windows(3)
        .any(|w| w[0].is_alphabetic() && w[1] == '/' && w[2].is_alphabetic() && !trimmed.contains("://"));
    if glued_slash && trimmed.split_whitespace().count() <= 8 {
        return true;
    }

    // Leading/trailing repeated dots glued to a short word (e.g. "...everyone" from noisy outline)
    if (trimmed.starts_with("..") || trimmed.ends_with(".."))
        && trimmed.split_whitespace().count() <= 3
    {
        return true;
    }

    let glued_dot = chars_vec.windows(3).any(|w| {
        w[0].is_ascii_lowercase() && w[1] == '.' && w[2].is_ascii_lowercase()
    });
    if glued_dot && !trimmed.contains("://") && !trimmed.contains('@') {
        let common_tlds = [".com", ".org", ".net", ".io", ".gov", ".edu", ".sa", ".dev", ".rs", ".exe", ".pdf", ".png", ".jpg"];
        let lower = trimmed.to_ascii_lowercase();
        if !common_tlds.iter().any(|tld| lower.contains(tld)) {
            return true;
        }
    }

    // Glued '=' or '+' directly against letters with mixed case (e.g. "MairvPoints=" from ruled notebook lines)
    let glued_math_noise = trimmed.split_whitespace().any(|w| {
        let cs: Vec<char> = w.chars().collect();
        let has_eq_or_plus = cs.contains(&'=') || cs.contains(&'+');
        let has_alpha = cs.iter().any(|c| c.is_ascii_alphabetic());
        let has_mid_upper = cs
            .windows(2)
            .any(|pair| pair[0].is_ascii_lowercase() && pair[1].is_ascii_uppercase());
        has_eq_or_plus && has_alpha && (has_mid_upper || cs.ends_with(&['=']) || cs.starts_with(&['+']))
    });
    if glued_math_noise {
        return true;
    }

    // Check for garbled short tokens: stray punctuation letters ("b,", "d!"), weird hyphenated case ("I-Oyo"),
    // or mid-word uppercase inside a single short word ("smeVeryone")
    let words: Vec<&str> = trimmed.split_whitespace().collect();
    if words.len() <= 5 {
        let has_stray_punct_letter = words.iter().any(|w| {
            let len = w.chars().count();
            if len == 2 {
                let mut it = w.chars();
                let a = it.next().unwrap();
                let b = it.next().unwrap();
                let a_letter_b_punct = a.is_ascii_alphabetic()
                    && !matches!(a, 'a' | 'A' | 'I')
                    && matches!(b, ',' | '.' | ';' | ':' | '\'' | '`' | '!');
                let a_punct_b_letter =
                    matches!(a, ',' | '.' | ';' | ':' | '\'' | '`' | '!') && b.is_ascii_alphabetic();
                a_letter_b_punct || a_punct_b_letter
            } else {
                false
            }
        });
        if has_stray_punct_letter {
            return true;
        }

        let has_weird_hyphen_mix = words.iter().any(|w| {
            let cs: Vec<char> = w.chars().collect();
            cs.len() >= 3
                && cs.len() <= 6
                && cs.contains(&'-')
                && cs.iter().filter(|c| c.is_uppercase()).count() >= 2
        });
        if has_weird_hyphen_mix {
            return true;
        }

        let weird_mixed_case = words.iter().any(|w| {
            let chars: Vec<char> = w.chars().collect();
            let has_non_ascii_latin = chars
                .iter()
                .any(|&ch| matches!(ch, '\u{00C0}'..='\u{024F}'));
            let has_mid_upper = chars
                .windows(2)
                .any(|pair| pair[0].is_lowercase() && pair[1].is_uppercase());
            (has_non_ascii_latin && (has_mid_upper || chars.iter().any(|c| c.is_ascii_alphabetic())))
                || (words.len() <= 2 && has_mid_upper)
        });
        if weird_mixed_case {
            return true;
        }
    }

    false
}

/// Heuristic quality score used to compare OCR candidates (e.g., EN vs AR, or Raw vs Isolated).
/// Higher is better. Penalizes gibberish symbols and OCR ligature glitches produced on noisy backgrounds.
pub fn ocr_candidate_score(text: &str, is_arabic_engine: bool) -> f32 {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return 0.0;
    }
    let c = analyze_scripts(trimmed);
    if c.total_non_ws == 0 {
        return 0.0;
    }

    let primary_letters = if is_arabic_engine {
        c.arabic
    } else {
        c.latin + c.other_alpha
    };
    let all_alnum = c.arabic + c.latin + c.other_alpha + c.digits;
    let symbols = c.total_non_ws.saturating_sub(all_alnum);

    // Penalize classic OCR noise characters (bullets, diacritic glitches like æ/ø/ß, stray pipes)
    let artifact_count = trimmed
        .chars()
        .filter(|&ch| {
            matches!(
                ch,
                '•' | '·'
                    | '°'
                    | '§'
                    | '¶'
                    | '¬'
                    | '¦'
                    | 'æ'
                    | 'Æ'
                    | 'œ'
                    | 'Œ'
                    | 'ø'
                    | 'Ø'
                    | 'ß'
                    | 'ð'
                    | 'þ'
                    | '~'
                    | '^'
                    | '|'
            )
        })
        .count();

    let primary_ratio = primary_letters as f32 / c.total_non_ws as f32;
    let symbol_ratio = (symbols + artifact_count * 2) as f32 / c.total_non_ws as f32;

    // Count real multi-char words in the expected script (supports EN, AR, Korean/CJK/Cyrillic!)
    let good_words = trimmed
        .split_whitespace()
        .filter(|w| {
            let matching = w
                .chars()
                .filter(|&ch| {
                    if is_arabic_engine {
                        is_arabic_char(ch)
                    } else {
                        ch.is_ascii_alphabetic()
                            || ch.is_ascii_digit()
                            || (ch.is_alphabetic() && !is_arabic_char(ch) && !matches!(ch, '\u{00C0}'..='\u{024F}'))
                    }
                })
                .count();
            matching >= 2
        })
        .count();

    let base = (primary_letters as f32).min(80.0) * 0.6 + (good_words as f32).min(30.0) * 2.5;
    let noise_penalty = if artifact_count > 0 { 0.45 } else { 1.0 };
    let multiplier =
        (0.35 + primary_ratio) * (1.0 - (symbol_ratio * 0.85).min(0.85)) * noise_penalty;
    (base * multiplier).max(0.0)
}

/// Picks whether to fall back to the secondary OCR engine.
/// If primary (English) returns empty or weak/noisy result, we run Arabic OCR and compare scores.
pub fn should_try_secondary_ocr(primary_en_text: &str) -> bool {
    let trimmed = primary_en_text.trim();
    if trimmed.is_empty() {
        return true;
    }
    let c = analyze_scripts(trimmed);
    if c.total_non_ws == 0 {
        return true;
    }
    let latin_ratio = c.latin as f32 / c.total_non_ws as f32;
    let score = ocr_candidate_score(trimmed, false);
    // When EN OCR reads Arabic pixels, it usually yields low latin_ratio or tiny fragmented garbage
    latin_ratio < 0.65 || score < 8.0 || c.latin < 4
}

pub fn format_source_badge(detected_code: &str) -> String {
    let clean = detected_code.trim();
    if clean.is_empty() || clean.eq_ignore_ascii_case("auto") {
        "AUTO".to_string()
    } else {
        clean
            .split(['-', '_'])
            .next()
            .unwrap_or(clean)
            .to_ascii_uppercase()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_arabic_and_english() {
        assert!(detect_is_arabic("مرحبا بكم في برنامج لمحة"));
        assert!(!detect_is_arabic("Hello world from Lamhah translator"));
        assert!(detect_is_arabic("برنامج Rust سريع جداً"));
        assert!(!detect_is_arabic("Using العربية word in long English sentence here"));
    }

    #[test]
    fn smart_auto_direction() {
        assert_eq!(
            resolve_languages("Hello world", TargetMode::AutoSmart, None),
            (Lang::Auto, Lang::Arabic)
        );
        assert_eq!(
            resolve_languages("السلام عليكم", TargetMode::AutoSmart, None),
            (Lang::Arabic, Lang::English)
        );
        assert_eq!(
            resolve_languages("Hello world", TargetMode::AutoSmart, Some(Lang::English)),
            (Lang::Auto, Lang::English)
        );
    }

    #[test]
    fn dual_pass_ocr_scoring_prefers_clean_arabic_over_en_garbage() {
        let en_garbage = "l_ . ' / , i .";
        let ar_clean = "مرحبا بك في عالم البرمجة";
        assert!(should_try_secondary_ocr(en_garbage));
        assert!(
            ocr_candidate_score(ar_clean, true) > ocr_candidate_score(en_garbage, false)
        );
    }

    #[test]
    fn clean_english_skips_secondary_ocr() {
        let en_clean = "Instant translation directly from your screen in milliseconds.";
        assert!(!should_try_secondary_ocr(en_clean));
        assert!(!ocr_looks_noisy(en_clean));
    }

    #[test]
    fn detects_garbled_video_subtitle_and_prefers_clean_text() {
        assert!(ocr_looks_noisy("•eæVeryone"));
        assert!(ocr_looks_noisy("smeVeryone"));
        assert!(ocr_looks_noisy("going.to everyonejright.now"));
        assert!(ocr_looks_noisy("Windows 10 d! I-Oyo"));
        assert!(ocr_looks_noisy(": ■ابwrا ملىى"));
        assert!(ocr_looks_noisy("reduction\n-4 MairvPoints= + Examples Conclusion"));
        assert!(!ocr_looks_noisy("everyone"));
        assert!(!ocr_looks_noisy("visit example.com today"));
        assert!(!ocr_looks_noisy("How to Write: Start with a short introduction."));
        assert!(ocr_candidate_score("everyone", false) > ocr_candidate_score("•eæVeryone", false));
    }
}
