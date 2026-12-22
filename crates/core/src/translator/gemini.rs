use crate::http::{HttpClient, HttpRequest};
use crate::lang::Lang;
use crate::translator::{build_ai_prompt, TranslationResult};
use serde_json::{json, Value};

pub fn translate(
    client: &dyn HttpClient,
    text: &str,
    source_hint: Lang,
    target_lang: Lang,
    api_key: &str,
    model: &str,
) -> Result<TranslationResult, String> {
    let model_name = if model.is_empty() {
        "gemini-2.5-flash-lite"
    } else {
        model
    };

    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{model_name}:generateContent"
    );

    let payload = json!({
        "contents": [{
            "role": "user",
            "parts": [{ "text": build_ai_prompt(text, target_lang) }]
        }],
        "generationConfig": {
            "temperature": 0.1
        }
    });

    let body = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
    let req = HttpRequest {
        method: "POST".to_string(),
        url,
        headers: vec![
            ("Content-Type".to_string(), "application/json".to_string()),
            ("x-goog-api-key".to_string(), api_key.to_string()),
        ],
        body: Some(body),
        timeout_ms: 15000,
    };

    let resp = client
        .send(&req)
        .map_err(|e| format!("تعذر الاتصال بـ Gemini ({e})"))?;

    if resp.status == 401 || resp.status == 403 {
        return Err("مفتاح Gemini API غير صالح أو مرفوض".to_string());
    }
    if resp.status == 429 {
        return Err("تم تجاوز حد طلبات Gemini مؤقتاً".to_string());
    }
    if resp.status < 200 || resp.status >= 300 {
        return Err(format!("خطأ من Gemini (HTTP {})", resp.status));
    }

    let v: Value =
        serde_json::from_str(&resp.text()).map_err(|_| "استجابة غير صالحة من Gemini".to_string())?;

    let translated = v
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

    let clean = translated.trim().to_string();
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::HttpResponse;

    struct MockGemini;
    impl HttpClient for MockGemini {
        fn send(&self, req: &HttpRequest) -> Result<HttpResponse, String> {
            assert!(req.headers.iter().any(|(k, v)| k == "x-goog-api-key" && v == "test-key"));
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
            "gemini-2.5-flash-lite",
        )
        .unwrap();
        assert_eq!(res.translated_text, "ترجمة احترافية طبيعية");
        assert_eq!(res.provider_label, "Gemini AI");
    }
}
