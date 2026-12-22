use crate::translator::TranslationResult;
use std::collections::VecDeque;

const MAX_CACHE_ENTRIES: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
struct CacheKey {
    text: String,
    target: String,
    engine_tag: String,
}

#[derive(Default)]
pub struct TranslationCache {
    entries: VecDeque<(CacheKey, TranslationResult)>,
}

impl TranslationCache {
    pub fn new() -> Self {
        Self {
            entries: VecDeque::with_capacity(MAX_CACHE_ENTRIES),
        }
    }

    pub fn get(&mut self, text: &str, target: &str, engine_tag: &str) -> Option<TranslationResult> {
        let pos = self.entries.iter().position(|(k, _)| {
            k.text == text && k.target == target && k.engine_tag == engine_tag
        })?;
        let (k, mut v) = self.entries.remove(pos)?;
        v.from_cache = true;
        let cloned = v.clone();
        self.entries.push_back((k, v));
        Some(cloned)
    }

    pub fn insert(
        &mut self,
        text: &str,
        target: &str,
        engine_tag: &str,
        result: TranslationResult,
    ) {
        if let Some(pos) = self.entries.iter().position(|(k, _)| {
            k.text == text && k.target == target && k.engine_tag == engine_tag
        }) {
            self.entries.remove(pos);
        }
        if self.entries.len() >= MAX_CACHE_ENTRIES {
            self.entries.pop_front();
        }
        self.entries.push_back((
            CacheKey {
                text: text.to_string(),
                target: target.to_string(),
                engine_tag: engine_tag.to_string(),
            },
            result,
        ));
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::Lang;

    #[test]
    fn caches_and_marks_cache_hit() {
        let mut cache = TranslationCache::new();
        let res = TranslationResult {
            translated_text: "مرحبا".to_string(),
            detected_source_lang: "en".to_string(),
            target_lang: Lang::Arabic,
            provider_label: "سريع".to_string(),
            from_cache: false,
        };
        cache.insert("hello", "ar", "free", res);
        let hit = cache.get("hello", "ar", "free").unwrap();
        assert_eq!(hit.translated_text, "مرحبا");
        assert!(hit.from_cache);
        assert!(cache.get("hello", "en", "free").is_none());
    }
}
