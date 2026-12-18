//! Thin adapter over `engram_judge_core::languages::Registry`.

use std::collections::BTreeMap;
use std::path::Path;

use engram_judge_core::languages::{
    default_language_max_len, default_language_threshold, Registry as CoreRegistry,
};

use crate::query::reuse::guards::LangFamily;

#[derive(Debug, Clone)]
pub(crate) struct ResolvedLanguage {
    pub(crate) name: String,
    pub(crate) threshold: f32,
    pub(crate) max_len: usize,
    pub(crate) model_stamp: String,
}

#[derive(Debug, Clone)]
pub(crate) struct Registry {
    pub(crate) languages: BTreeMap<String, ResolvedLanguage>,
    inner: CoreRegistry,
}

impl Registry {
    pub(crate) fn discover() -> Result<Self, String> {
        let inner = CoreRegistry::discover().map_err(|e| e.to_string())?;
        Ok(Self::from_core(inner))
    }

    #[allow(dead_code)]
    pub(crate) fn load(root: &Path) -> Result<Self, String> {
        let inner = CoreRegistry::load(root).map_err(|e| e.to_string())?;
        Ok(Self::from_core(inner))
    }

    fn from_core(inner: CoreRegistry) -> Self {
        let mut languages = BTreeMap::new();
        for name in inner.names() {
            if let Ok(lang) = inner.resolve(Some(&name)) {
                let threshold = lang
                    .threshold
                    .unwrap_or_else(|| default_language_threshold(&name))
                    .clamp(0.0, 1.0);
                let max_len = lang
                    .max_len
                    .unwrap_or_else(|| default_language_max_len(&name))
                    .clamp(8, 8192);
                languages.insert(
                    name,
                    ResolvedLanguage {
                        name: lang.name,
                        threshold,
                        max_len,
                        model_stamp: lang.model_stamp,
                    },
                );
            }
        }
        Self { languages, inner }
    }

    #[cfg(feature = "judge")]
    pub(crate) fn core(&self) -> &CoreRegistry {
        &self.inner
    }

    pub(crate) fn get(&self, lang: LangFamily) -> Option<&ResolvedLanguage> {
        language_name(lang).and_then(|name| self.languages.get(name))
    }

    pub(crate) fn stamps_differ(&self, other: &Self) -> bool {
        self.inner.stamps_differ(&other.inner)
    }
}

pub(crate) fn language_name(lang: LangFamily) -> Option<&'static str> {
    match lang {
        LangFamily::Python => Some("python"),
        LangFamily::Rust => Some("rust"),
        LangFamily::TsJs => Some("typescript"),
        _ => None,
    }
}
