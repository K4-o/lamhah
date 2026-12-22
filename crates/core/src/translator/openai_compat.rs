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
    base_url: &str,
    model: &str,
) -> Result<TranslationResult, String> {
    let base = if base_url.is_empty() {
        "https://api.openai.com/v1"
    } else {
        base_url.trim_end_matches('/')
    };
    let model_name = if model.is_empty() {
        "gpt-4o-mini"
    } else {
        model
    };

    let url = format!("{base}/chat/completions");
    let payload = json!({
        "model": model_name,
        "temperature": 0.1,
        "messages": [
            { "role": "user", "content": build_ai_prompt(text, target_lang) }
        ]
    });

    let mut headers = vec![("Content-Type".to_string(), "application/json".to_string())];
    if !api_key.is_empty() {
        headers.push(("Authorization".to_string(), format!("Bearer {api_key}")));
    }

    let req = HttpRequest {
        method: "POST".to_string(),
        url,
        headers,
        body: Some(serde_json::to_vec(&payload).map_err(|e| e.to_string())?),
        timeout_ms: 15000,
    };

    let resp = client
        .send(&req)
        .map_err(|e| format!("تعذر الاتصال بمحرك AI ({e})"))?;

    if resp.status == 401 || resp.status == 403 {
        return Err("مفتاح API غير صالح أو مرفوض".to_string());
    }
    if resp.status == 429 {
        return Err("تم تجاوز حد الطلبات مؤقتاً".to_string());
    }
    if resp.status < 200 || resp.status >= 300 {
        return Err(format!("خطأ من خادم AI (HTTP {})", resp.status));
    }

    let v: Value =
        serde_json::from_str(&resp.text()).map_err(|_| "استجابة غير صالحة من محرك AI".to_string())?;

    let translated = v
        .get("choices")
        .and_then(|c| c.get(0))
        .and_then(|c| c.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(|t| t.as_str())
        .unwrap_or_default()
        .trim()
        .to_string();

    if translated.is_empty() {
        return Err("لم يرجع محرك AI نصاً مترجماً".to_string());
    }

    Ok(TranslationResult {
        translated_text: translated,
        detected_source_lang: source_hint.code().to_string(),
        target_lang,
        provider_label: "AI".to_string(),
        from_cache: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::HttpResponse;

    struct MockOpenAi;
    impl HttpClient for MockOpenAi {
        fn send(&self, req: &HttpRequest) -> Result<HttpResponse, String> {
            assert_eq!(req.url, "https://api.openai.com/v1/chat/completions");
            Ok(HttpResponse {
                status: 200,
                body: r#"{"choices":[{"message":{"content":"اختبار ناجح"}}]}"#
                    .as_bytes()
                    .to_vec(),
            })
        }
    }

    #[test]
    fn parses_openai_response() {
        let res = translate(
            &MockOpenAi,
            "Successful test",
            Lang::Auto,
            Lang::Arabic,
            "sk-test",
            "https://api.openai.com/v1/",
            "gpt-4o-mini",
        )
        .unwrap();
        assert_eq!(res.translated_text, "اختبار ناجح");
    }
}
