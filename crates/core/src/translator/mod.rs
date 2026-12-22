pub mod gemini;
pub mod google_free;
pub mod openai_compat;

use crate::config::EngineKind;
use crate::http::HttpClient;
use crate::lang::Lang;

#[derive(Debug, Clone)]
pub struct TranslationResult {
    pub translated_text: String,
    pub detected_source_lang: String,
    pub target_lang: Lang,
    pub provider_label: String,
    pub from_cache: bool,
}

#[derive(Debug, Clone)]
pub struct TranslateRequest<'a> {
    pub text: &'a str,
    pub source_hint: Lang,
    pub target_lang: Lang,
    pub engine: EngineKind,
    pub gemini_api_key: &'a str,
    pub gemini_model: &'a str,
    pub openai_api_key: &'a str,
    pub openai_base_url: &'a str,
    pub openai_model: &'a str,
}

pub fn translate(
    client: &dyn HttpClient,
    req: &TranslateRequest<'_>,
) -> Result<TranslationResult, String> {
    let trimmed = req.text.trim();
    if trimmed.is_empty() {
        return Err("لم يتم العثور على نص للترجمة".to_string());
    }

    match req.engine {
        EngineKind::FreeFast => {
            google_free::translate(client, trimmed, req.source_hint, req.target_lang)
        }
        EngineKind::Gemini => {
            if req.gemini_api_key.trim().is_empty() {
                return Err(
                    "مفتاح Gemini API غير مضبوط — أضفه من الإعدادات أو بدّل إلى الوضع السريع"
                        .to_string(),
                );
            }
            gemini::translate(
                client,
                trimmed,
                req.source_hint,
                req.target_lang,
                req.gemini_api_key.trim(),
                req.gemini_model.trim(),
            )
        }
        EngineKind::OpenAiCompat => {
            if req.openai_api_key.trim().is_empty()
                && !req.openai_base_url.contains("localhost")
                && !req.openai_base_url.contains("127.0.0.1")
            {
                return Err(
                    "مفتاح OpenAI API غير مضبوط — أضفه من الإعدادات أو بدّل إلى الوضع السريع"
                        .to_string(),
                );
            }
            openai_compat::translate(
                client,
                trimmed,
                req.source_hint,
                req.target_lang,
                req.openai_api_key.trim(),
                req.openai_base_url.trim(),
                req.openai_model.trim(),
            )
        }
    }
}

pub(crate) fn build_ai_prompt(text: &str, target: Lang) -> String {
    let target_name = match target {
        Lang::Arabic => "natural, clear, fluent Modern Standard Arabic",
        Lang::English => "natural, clear, fluent English",
        Lang::Auto => "natural, clear Arabic",
    };
    format!(
        "Translate the following text into {target_name}.\n\
         Rules:\n\
         - Output ONLY the translation itself, with no explanations, notes, or markdown quotes.\n\
         - Preserve paragraph breaks, bullet points, and technical terms accurately.\n\
         - If the text is a single word or short phrase, give the most accurate natural translation.\n\n\
         Text:\n{text}"
    )
}
