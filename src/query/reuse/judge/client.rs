//! In-process semantic judge session shared by CLI and `eg mcp`.
//!
//! When compiled with `--features judge`, delegates directly to
//! `engram_judge::JudgeEngine` (zero subprocess IPC). Without the feature,
//! degrades gracefully while keeping `engram-judge-core` active.

use std::time::Duration;
#[cfg(feature = "judge")]
use std::time::Instant;

use super::registry::Registry;

pub(crate) enum SendOutcome {
    #[allow(dead_code)]
    Ok(String),
    #[allow(dead_code)]
    Oversized,
    Failed,
}

#[cfg(feature = "judge")]
pub struct JudgeSession {
    registry: Registry,
    engine: Option<engram_judge::JudgeEngine>,
    last_used: Instant,
}

#[cfg(not(feature = "judge"))]
pub struct JudgeSession {
    registry: Registry,
}

impl JudgeSession {
    pub(crate) fn new(registry: Registry) -> Self {
        #[cfg(feature = "judge")]
        {
            Self {
                registry,
                engine: None,
                last_used: Instant::now(),
            }
        }
        #[cfg(not(feature = "judge"))]
        {
            Self { registry }
        }
    }

    pub(crate) fn registry(&self) -> &Registry {
        &self.registry
    }

    #[cfg(feature = "judge")]
    fn ensure_engine(&mut self) -> Option<&mut engram_judge::JudgeEngine> {
        self.last_used = Instant::now();
        if self.engine.is_none() {
            let opts = engram_judge::EngineOptions::default();
            self.engine =
                engram_judge::JudgeEngine::from_registry(self.registry.core().clone(), opts).ok();
        }
        self.engine.as_mut()
    }

    pub(crate) fn reap_if_idle(&mut self, ttl: Duration) {
        #[cfg(feature = "judge")]
        if self.last_used.elapsed() >= ttl {
            if let Some(engine) = self.engine.as_mut() {
                engine.reap_loaded();
            }
        }
        #[cfg(not(feature = "judge"))]
        let _ = ttl;
    }

    pub(crate) fn similarity_outcome(
        &mut self,
        language: &str,
        text_a: &str,
        text_b: &str,
    ) -> SendOutcome {
        #[cfg(feature = "judge")]
        {
            let Some(engine) = self.ensure_engine() else {
                return SendOutcome::Failed;
            };
            let Ok((_, verdict)) = engine.similarity(Some(language), text_a, text_b) else {
                return SendOutcome::Failed;
            };
            match serde_json::to_string(&verdict) {
                Ok(json) => SendOutcome::Ok(json),
                Err(_) => SendOutcome::Failed,
            }
        }
        #[cfg(not(feature = "judge"))]
        {
            let _ = (language, text_a, text_b);
            SendOutcome::Failed
        }
    }

    pub(crate) fn embed(&mut self, language: &str, text: &str) -> Option<Vec<f32>> {
        self.embed_with_task(language, EmbedTaskKind::Code, text)
    }

    pub(crate) fn embed_with_task(
        &mut self,
        language: &str,
        task: EmbedTaskKind,
        text: &str,
    ) -> Option<Vec<f32>> {
        #[cfg(feature = "judge")]
        {
            let engine = self.ensure_engine()?;
            let vec = engine
                .embed_with_task(Some(language), task.to_judge(), text)
                .ok()?;
            let valid = !vec.is_empty() && vec.iter().all(|v| v.is_finite());
            valid.then_some(vec)
        }
        #[cfg(not(feature = "judge"))]
        {
            let _ = (language, task, text);
            None
        }
    }

    pub(crate) fn embed_batch(&mut self, language: &str, texts: &[&str]) -> Option<Vec<Vec<f32>>> {
        self.embed_batch_with_task(language, EmbedTaskKind::Code, texts)
    }

    pub(crate) fn embed_batch_with_task(
        &mut self,
        language: &str,
        task: EmbedTaskKind,
        texts: &[&str],
    ) -> Option<Vec<Vec<f32>>> {
        if texts.is_empty() {
            return Some(Vec::new());
        }
        #[cfg(feature = "judge")]
        {
            let engine = self.ensure_engine()?;
            let vecs = engine
                .embed_batch_with_task(Some(language), task.to_judge(), texts)
                .ok()?;
            let valid = vecs.len() == texts.len()
                && vecs
                    .iter()
                    .all(|v| !v.is_empty() && v.iter().all(|x| x.is_finite()));
            valid.then_some(vecs)
        }
        #[cfg(not(feature = "judge"))]
        {
            let _ = (language, task, texts);
            None
        }
    }

    pub(crate) fn similarity_batch(
        &mut self,
        language: &str,
        pairs: &[(&str, &str)],
    ) -> Option<Vec<String>> {
        if pairs.is_empty() {
            return Some(Vec::new());
        }
        #[cfg(feature = "judge")]
        {
            let engine = self.ensure_engine()?;
            let (_, verdicts) = engine.similarity_batch(Some(language), pairs).ok()?;
            if verdicts.len() != pairs.len() {
                return None;
            }
            verdicts
                .iter()
                .map(|v| serde_json::to_string(v).ok())
                .collect()
        }
        #[cfg(not(feature = "judge"))]
        {
            let _ = (language, pairs);
            None
        }
    }

    /// Score a precomputed cosine without running the transformer.
    pub(crate) fn score_precomputed(
        &mut self,
        language: &str,
        raw_cosine: f32,
        text_a: &str,
        text_b: &str,
    ) -> Option<(bool, f32)> {
        #[cfg(feature = "judge")]
        {
            let engine = self.ensure_engine()?;
            let (_, verdict) = engine
                .score_precomputed(Some(language), raw_cosine, text_a, text_b)
                .ok()?;
            Some((verdict.decision == "duplicate", verdict.similarity))
        }
        #[cfg(not(feature = "judge"))]
        {
            let _ = (language, raw_cosine, text_a, text_b);
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum EmbedTaskKind {
    Code,
    Query,
    Memory,
}

#[cfg(feature = "judge")]
impl EmbedTaskKind {
    fn to_judge(self) -> engram_judge::EmbedTask {
        match self {
            Self::Code => engram_judge::EmbedTask::Code,
            Self::Query => engram_judge::EmbedTask::Query,
            Self::Memory => engram_judge::EmbedTask::Memory,
        }
    }
}
