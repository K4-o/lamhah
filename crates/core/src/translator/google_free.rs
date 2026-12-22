use crate::http::{percent_encode, HttpClient, HttpRequest};
use crate::lang::Lang;
use crate::translator::TranslationResult;
use serde_json::Value;

const MAX_CHUNK_CHARS: usize = 1500;

pub fn translate(
    client: &dyn HttpClient,
    text: &str,
    source_hint: Lang,
    target_lang: Lang,
) -> Result<TranslationResult, String> {
    match translate_google(client, text, target_lang) {
        Ok(res) => Ok(res),
        Err(google_err) => {
            // Automatic fallback to MyMemory free API if Google fails or rate-limits
            match translate_mymemory(client, text, source_hint, target_lang) {
                Ok(res) => Ok(res),
                Err(_) => Err(google_err),
            }
        }
    }
}

fn translate_google(
    client: &dyn HttpClient,
    text: &str,
    target_lang: Lang,
) -> Result<TranslationResult, String> {
    let chunks = split_chunks(text, MAX_CHUNK_CHARS);
    let mut combined = String::new();
    let mut detected = String::from("auto");

    for (idx, chunk) in chunks.iter().enumerate() {
        let encoded = percent_encode(chunk);
        let url = format!(
            "https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl={}&dt=t&q={}",
            target_lang.code(),
            encoded
        );

        let req = HttpRequest {
            method: "GET".to_string(),
            url,
            headers: vec![(
                "User-Agent".to_string(),
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64)".to_string(),
            )],
            body: None,
            timeout_ms: 8000,
        };

        let resp = client
            .send(&req)
            .map_err(|e| format!("تعذر الاتصال بخدمة الترجمة ({e})"))?;

        if resp.status == 429 {
            return Err("تم تجاوز الحد المؤقت لخدمة الترجمة المجانية، حاول بعد لحظات".to_string());
        }
        if resp.status < 200 || resp.status >= 300 {
            return Err(format!("خطأ من خادم الترجمة (HTTP {})", resp.status));
        }

        let (part, src) = parse_google_response(&resp.text())?;
        if idx == 0 && !src.is_empty() {
            detected = src;
        }
        if idx > 0 && !combined.is_empty() {
            combined.push('\n');
        }
        combined.push_str(&part);
    }

    Ok(TranslationResult {
        translated_text: combined.trim().to_string(),
        detected_source_lang: detected,
        target_lang,
        provider_label: "سريع".to_string(),
        from_cache: false,
    })
}

fn parse_google_response(body: &str) -> Result<(String, String), String> {
    let v: Value =
        serde_json::from_str(body).map_err(|_| "استجابة غير صالحة من خدمة الترجمة".to_string())?;

    let segments = v
        .get(0)
        .and_then(|x| x.as_array())
        .ok_or_else(|| "لم تُرجع خدمة الترجمة نصاً صالحاً".to_string())?;

    let mut translated = String::new();
    for seg in segments {
        if let Some(piece) = seg.get(0).and_then(|s| s.as_str()) {
            translated.push_str(piece);
        }
    }

    let detected = v
        .get(2)
        .and_then(|x| x.as_str())
        .unwrap_or("auto")
        .to_string();

    if translated.trim().is_empty() {
        return Err("الترجمة الواردة فارغة".to_string());
    }

    Ok((translated, detected))
}

fn translate_mymemory(
    client: &dyn HttpClient,
    text: &str,
    source_hint: Lang,
    target_lang: Lang,
) -> Result<TranslationResult, String> {
    let src_code = match source_hint {
        Lang::Arabic => "ar",
        Lang::English => "en",
        Lang::Auto => {
            if target_lang == Lang::Arabic {
                "en"
            } else {
                "ar"
            }
        }
    };
    let clipped: String = text.chars().take(480).collect();
    let url = format!(
        "https://api.mymemory.translated.net/get?q={}&langpair={}%7C{}",
        percent_encode(&clipped),
        src_code,
        target_lang.code()
    );
    let req = HttpRequest {
        method: "GET".to_string(),
        url,
        headers: vec![("User-Agent".to_string(), "Lamhah/0.1".to_string())],
        body: None,
        timeout_ms: 8000,
    };

    let resp = client.send(&req)?;
    if resp.status < 200 || resp.status >= 300 {
        return Err(format!("MyMemory HTTP {}", resp.status));
    }

    let v: Value = serde_json::from_str(&resp.text()).map_err(|e| e.to_string())?;
    let translated = v
        .get("responseData")
        .and_then(|d| d.get("translatedText"))
        .and_then(|t| t.as_str())
        .ok_or_else(|| "Invalid MyMemory response".to_string())?;

    if translated.trim().is_empty()
        || translated.to_ascii_uppercase().contains("MYMEMORY WARNING")
    {
        return Err("Empty or quota-limited MyMemory response".to_string());
    }

    Ok(TranslationResult {
        translated_text: translated.trim().to_string(),
        detected_source_lang: src_code.to_string(),
        target_lang,
        provider_label: "احتياطي".to_string(),
        from_cache: false,
    })
}

fn split_chunks(text: &str, max_chars: usize) -> Vec<String> {
    if text.chars().count() <= max_chars {
        return vec![text.to_string()];
    }

    let mut chunks = Vec::new();
    let mut current = String::new();
    let mut current_len = 0;

    for para in text.split('\n') {
        let p_len = para.chars().count();
        if current_len > 0 && current_len + p_len + 1 > max_chars {
            chunks.push(current);
            current = String::new();
            current_len = 0;
        }
        if p_len > max_chars {
            // Hard split long single paragraph by words
            for word in para.split_whitespace() {
                let w_len = word.chars().count();
                if current_len > 0 && current_len + w_len + 1 > max_chars {
                    chunks.push(current);
                    current = String::new();
                    current_len = 0;
                }
                if !current.is_empty() {
                    current.push(' ');
                    current_len += 1;
                }
                current.push_str(word);
                current_len += w_len;
            }
        } else {
            if !current.is_empty() {
                current.push('\n');
                current_len += 1;
            }
            current.push_str(para);
            current_len += p_len;
        }
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::HttpResponse;

    struct MockClient {
        status: u16,
        body: String,
    }

    impl HttpClient for MockClient {
        fn send(&self, _req: &HttpRequest) -> Result<HttpResponse, String> {
            Ok(HttpResponse {
                status: self.status,
                body: self.body.as_bytes().to_vec(),
            })
        }
    }

    #[test]
    fn parses_google_translate_segments() {
        let mock = MockClient {
            status: 200,
            body: r#"[[["مرحبا بالعالم","Hello world",null,null,10],[" كيف حالك؟"," How are you?",null,null,10]],null,"en"]"#.to_string(),
        };
        let res = translate(&mock, "Hello world How are you?", Lang::Auto, Lang::Arabic).unwrap();
        assert_eq!(res.translated_text, "مرحبا بالعالم كيف حالك؟");
        assert_eq!(res.detected_source_lang, "en");
        assert_eq!(res.target_lang, Lang::Arabic);
    }

    #[test]
    fn splits_large_text_cleanly() {
        let big = "hello world ".repeat(250);
        let chunks = split_chunks(&big, 500);
        assert!(chunks.len() >= 5);
        assert!(chunks.iter().all(|c| c.chars().count() <= 500));
    }
}
