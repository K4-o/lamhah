use crate::config::TargetMode;
use crate::http::{HttpClient, HttpRequest};
use crate::lang::{detect_is_arabic, Lang};
use crate::translator::{build_ai_prompt, TranslationResult};
use serde_json::{json, Value};

pub const DEFAULT_GEMINI_MODEL: &str = "gemini-3.5-flash-lite";

#[derive(Debug, Clone)]
pub struct VisionTranslationResult {
    pub source_text: String,
    pub result: TranslationResult,
}

fn call_gemini_generate(
    client: &dyn HttpClient,
    api_key: &str,
    model: &str,
    payload: &Value,
    timeout_ms: u32,
) -> Result<String, String> {
    let primary_model = if model.trim().is_empty() {
        DEFAULT_GEMINI_MODEL
    } else {
        model.trim()
    };

    let body = serde_json::to_vec(payload).map_err(|e| e.to_string())?;
    let try_model = |m: &str| -> Result<(u16, String), String> {
        let url = format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{m}:generateContent"
        );
        let req = HttpRequest {
            method: "POST".to_string(),
            url,
            headers: vec![
                ("Content-Type".to_string(), "application/json".to_string()),
                ("x-goog-api-key".to_string(), api_key.to_string()),
            ],
            body: Some(body.clone()),
            timeout_ms,
        };
        let resp = client
            .send(&req)
            .map_err(|e| format!("تعذر الاتصال بـ Gemini ({e})"))?;
        Ok((resp.status, resp.text()))
    };

    let (mut status, mut text_body) = try_model(primary_model)?;

    // Graceful fallback: if user's saved model name is deprecated/404, retry seamlessly with current Flash-Lite!
    if status == 404 && !primary_model.eq_ignore_ascii_case(DEFAULT_GEMINI_MODEL) {
        if let Ok((s2, b2)) = try_model(DEFAULT_GEMINI_MODEL) {
            status = s2;
            text_body = b2;
        }
    }

    if status == 401 || status == 403 {
        return Err("مفتاح Gemini API غير صالح أو مرفوض".to_string());
    }
    if status == 429 {
        return Err("تم تجاوز حد طلبات Gemini مؤقتاً".to_string());
    }
    if !(200..300).contains(&status) {
        return Err(format!("خطأ من Gemini (HTTP {status})"));
    }

    let v: Value =
        serde_json::from_str(&text_body).map_err(|_| "استجابة غير صالحة من Gemini".to_string())?;

    let out = v
        .get("candidates")
        .and_then(|c| c.get(0))
        .and_then(|c| c.get("content"))
        .and_then(|c| c.get("parts"))
        .and_then(|p| p.as_array())
        .map(|parts| {
            parts
                .iter()
                .filter_map(|p| p.get("text").and_then(|t| t.as_str()))
                .collect::<String>()
        })
        .unwrap_or_default();

    Ok(out.trim().to_string())
}

pub fn translate(
    client: &dyn HttpClient,
    text: &str,
    source_hint: Lang,
    target_lang: Lang,
    api_key: &str,
    model: &str,
) -> Result<TranslationResult, String> {
    let payload = json!({
        "contents": [{
            "role": "user",
            "parts": [{ "text": build_ai_prompt(text, target_lang) }]
        }],
        "generationConfig": {
            "temperature": 0.1
        }
    });

    let clean = call_gemini_generate(client, api_key, model, &payload, 15_000)?;
    if clean.is_empty() {
        return Err("لم يرجع Gemini نصاً مترجماً".to_string());
    }

    Ok(TranslationResult {
        translated_text: clean,
        detected_source_lang: source_hint.code().to_string(),
        target_lang,
        provider_label: "Gemini AI".to_string(),
        from_cache: false,
    })
}

/// True multimodal Vision OCR + Translation in ONE fast API call:
/// Sends the cropped screenshot PNG directly to Gemini so ANY language (Korean, Japanese, Chinese,
/// Arabic, English, handwriting, stylized fonts) is read and translated accurately without local OCR limits!
pub fn translate_image(
    client: &dyn HttpClient,
    png_base64: &str,
    target_mode: TargetMode,
    forced_target: Option<Lang>,
    api_key: &str,
    model: &str,
) -> Result<VisionTranslationResult, String> {
    if api_key.trim().is_empty() {
        return Err("يرجى إدخال مفتاح Gemini API في الإعدادات".to_string());
    }

    let target_instruction = match forced_target {
        Some(Lang::Arabic) => "Translate the extracted text into natural, clear Arabic.",
        Some(Lang::English) => "Translate the extracted text into natural, clear English.",
        _ => match target_mode {
            TargetMode::Arabic => "Translate the extracted text into natural, clear Arabic.",
            TargetMode::English => "Translate the extracted text into natural, clear English.",
            TargetMode::AutoSmart => {
                "If the text in the image is predominantly Arabic, translate it into natural, clear English. \
                 Otherwise (including English, Korean, Japanese, Chinese, French, etc.), translate it into natural, clear Arabic."
            }
        },
    };

    let prompt = format!(
        "Read ALL visible text accurately from this image (preserve line breaks naturally, ignore any half-sliced cut-off lines on the extreme edges). \
         {target_instruction} \
         Return ONLY valid JSON with these exact 3 keys: \
         {{\"source\": \"<exact original text>\", \"lang\": \"<2-letter ISO 639-1 source language code like ko, en, ja, zh, ar>\", \"translation\": \"<translated text>\"}}. \
         If there is no readable text in the image, return {{\"source\": \"\", \"lang\": \"\", \"translation\": \"\"}}."
    );

    let payload = json!({
        "contents": [{
            "role": "user",
            "parts": [
                { "text": prompt },
                {
                    "inline_data": {
                        "mime_type": "image/png",
                        "data": png_base64
                    }
                }
            ]
        }],
        "generationConfig": {
            "temperature": 0.1,
            "responseMimeType": "application/json"
        }
    });

    let raw = call_gemini_generate(client, api_key, model, &payload, 25_000)?;
    if raw.is_empty() {
        return Err("لم يرجع Gemini نتيجة لقراءة الصورة".to_string());
    }

    // Strip optional ```json ... ``` markdown fences just in case
    let trimmed = raw
        .trim()
        .trim_start_matches("```json")
        .trim_start_matches("```")
        .trim_end_matches("```")
        .trim();

    let parsed: Value = serde_json::from_str(trimmed)
        .map_err(|_| "استجابة JSON غير صالحة من Gemini Vision".to_string())?;

    let source_text = parsed
        .get("source")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let translated_text = parsed
        .get("translation")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let detected_lang = parsed
        .get("lang")
        .and_then(|v| v.as_str())
        .unwrap_or("auto")
        .trim()
        .to_ascii_lowercase();

    if source_text.is_empty() && translated_text.is_empty() {
        return Err("لم يُعثر على نص واضح داخل المنطقة المحددة".to_string());
    }

    let resolved_target = match forced_target {
        Some(t) if t != Lang::Auto => t,
        _ => match target_mode {
            TargetMode::Arabic => Lang::Arabic,
            TargetMode::English => Lang::English,
            TargetMode::AutoSmart => {
                if detect_is_arabic(&translated_text) {
                    Lang::Arabic
                } else {
                    Lang::English
                }
            }
        },
    };

    Ok(VisionTranslationResult {
        source_text,
        result: TranslationResult {
            translated_text,
            detected_source_lang: if detected_lang.is_empty() {
                "auto".to_string()
            } else {
                detected_lang
            },
            target_lang: resolved_target,
            provider_label: "Gemini AI".to_string(),
            from_cache: false,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::HttpResponse;

    struct MockGemini;
    impl HttpClient for MockGemini {
        fn send(&self, req: &HttpRequest) -> Result<HttpResponse, String> {
            assert!(req.headers.iter().any(|(k, v)| k == "x-goog-api-key" && v == "test-key"));
            let body_str = String::from_utf8_lossy(req.body.as_deref().unwrap_or(&[]));
            if body_str.contains("inline_data") {
                return Ok(HttpResponse {
                    status: 200,
                    body: r#"{"candidates":[{"content":{"parts":[{"text":"{\"source\":\"안녕하세요\",\"lang\":\"ko\",\"translation\":\"مرحباً\"}"}]}}]}"#
                        .as_bytes()
                        .to_vec(),
                });
            }
            Ok(HttpResponse {
                status: 200,
                body: r#"{"candidates":[{"content":{"parts":[{"text":"ترجمة احترافية طبيعية"}]}}]}"#
                    .as_bytes()
                    .to_vec(),
            })
        }
    }

    #[test]
    fn parses_gemini_response() {
        let res = translate(
            &MockGemini,
            "Natural professional translation",
            Lang::Auto,
            Lang::Arabic,
            "test-key",
            DEFAULT_GEMINI_MODEL,
        )
        .unwrap();
        assert_eq!(res.translated_text, "ترجمة احترافية طبيعية");
        assert_eq!(res.provider_label, "Gemini AI");
    }

    #[test]
    fn parses_gemini_vision_korean_to_arabic() {
        let res = translate_image(
            &MockGemini,
            "iVBORw0KGgo=",
            TargetMode::AutoSmart,
            None,
            "test-key",
            DEFAULT_GEMINI_MODEL,
        )
        .unwrap();
        assert_eq!(res.source_text, "안녕하세요");
        assert_eq!(res.result.detected_source_lang, "ko");
        assert_eq!(res.result.translated_text, "مرحباً");
        assert_eq!(res.result.target_lang, Lang::Arabic);
        assert_eq!(res.result.provider_label, "Gemini AI");
    }
}
