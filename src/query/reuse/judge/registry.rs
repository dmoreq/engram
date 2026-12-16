//! Registry discovery for `eg-judge` v1.1.3 (`$EG_ENGRAM_MODELS` or `~/.engram/judge/models`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::Deserialize;

use crate::query::reuse::guards::LangFamily;

#[derive(Debug, Deserialize)]
struct IndexFile {
    #[serde(default = "default_schema")]
    schema: u32,
    #[serde(default)]
    languages: BTreeMap<String, LanguageSpec>,
}

fn default_schema() -> u32 {
    1
}

#[derive(Debug, Deserialize)]
struct LanguageSpec {
    dir: String,
    #[serde(default)]
    checkpoint: Option<String>,
    #[serde(default)]
    threshold: Option<f32>,
    #[serde(default)]
    max_len: Option<usize>,
}

#[derive(Debug, Clone)]
pub(crate) struct ResolvedLanguage {
    pub(crate) name: String,
    pub(crate) threshold: f32,
    pub(crate) max_len: usize,
    pub(crate) model_stamp: String,
}

#[derive(Debug, Clone)]
pub(crate) struct Registry {
    pub(crate) root: PathBuf,
    pub(crate) languages: BTreeMap<String, ResolvedLanguage>,
}

impl Registry {
    pub(crate) fn discover() -> Result<Self, String> {
        let root = resolve_root()?;
        Self::load(&root)
    }

    pub(crate) fn load(root: &Path) -> Result<Self, String> {
        let canon_root = std::fs::canonicalize(root)
            .map_err(|_| format!("no registry at {}; set EG_ENGRAM_MODELS", root.display()))?;
        let index_path = canon_root.join("index.json");
        let raw = crate::walk::read_capped(&index_path, 64 * 1024).ok_or_else(|| {
            format!(
                "no registry index.json at {}; set EG_ENGRAM_MODELS",
                index_path.display()
            )
        })?;
        let index: IndexFile = serde_json::from_str(&raw)
            .map_err(|e| format!("invalid {}: {e}", index_path.display()))?;
        if index.schema != 1 {
            return Err(format!(
                "unsupported registry schema {} in {}",
                index.schema,
                index_path.display()
            ));
        }
        let index_stamp = file_stamp(&index_path);
        let mut languages = BTreeMap::new();
        for (name, spec) in index.languages {
            let Some(dir) = resolve_checkpoint_dir(&canon_root, &spec.dir) else {
                continue;
            };
            if !is_regular_file(&dir.join("model.safetensors")) {
                continue;
            }
            let (default_thresh, default_max_len) = match name.as_str() {
                "typescript" => (0.65, 1024),
                _ => (0.5, 512),
            };
            let threshold = spec.threshold.unwrap_or(default_thresh).clamp(0.0, 1.0);
            let max_len = spec.max_len.unwrap_or(default_max_len).clamp(8, 8192);
            let checkpoint = spec.checkpoint.unwrap_or_else(|| spec.dir.clone());
            let weights_stamp = file_stamp(&dir.join("model.safetensors"));
            let lazy_stamp = file_stamp(&dir.join("lazy.json"));
            let model_stamp = format!(
                "{name}|{checkpoint}|{threshold:.4}|{max_len}|{index_stamp}|{weights_stamp}|{lazy_stamp}"
            );
            languages.insert(
                name.clone(),
                ResolvedLanguage {
                    name,
                    threshold,
                    max_len,
                    model_stamp,
                },
            );
        }
        if languages.is_empty() {
            return Err(format!(
                "no installed language checkpoints in {}",
                index_path.display()
            ));
        }
        Ok(Self {
            root: canon_root,
            languages,
        })
    }

    pub(crate) fn get(&self, lang: LangFamily) -> Option<&ResolvedLanguage> {
        language_name(lang).and_then(|name| self.languages.get(name))
    }

    pub(crate) fn stamps_differ(&self, other: &Self) -> bool {
        self.root != other.root
            || self.languages.len() != other.languages.len()
            || self.languages.iter().any(|(k, v)| {
                other
                    .languages
                    .get(k)
                    .is_none_or(|ov| ov.model_stamp != v.model_stamp)
            })
    }
}

pub(crate) fn resolve_root() -> Result<PathBuf, String> {
    if let Ok(value) = std::env::var("EG_ENGRAM_MODELS") {
        if !value.is_empty() {
            return Ok(PathBuf::from(value));
        }
    }
    let home =
        std::env::var("HOME").map_err(|_| "HOME is unset; set EG_ENGRAM_MODELS".to_string())?;
    Ok(PathBuf::from(home)
        .join(".engram")
        .join("judge")
        .join("models"))
}

pub(crate) fn language_name(lang: LangFamily) -> Option<&'static str> {
    match lang {
        LangFamily::Python => Some("python"),
        LangFamily::Rust => Some("rust"),
        LangFamily::TsJs => Some("typescript"),
        LangFamily::Other(_) => None,
    }
}

fn resolve_checkpoint_dir(canon_root: &Path, raw: &str) -> Option<PathBuf> {
    if raw != "." && !crate::query::staleness::safe_index_path(raw) {
        return None;
    }
    let dir = std::fs::canonicalize(canon_root.join(raw)).ok()?;
    dir.starts_with(canon_root).then_some(dir)
}

fn is_regular_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .map(|meta| meta.file_type().is_file())
        .unwrap_or(false)
}

fn file_stamp(path: &Path) -> String {
    std::fs::symlink_metadata(path)
        .ok()
        .filter(|meta| meta.file_type().is_file())
        .map(|meta| {
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            format!("{}-{mtime}", meta.len())
        })
        .unwrap_or_else(|| "0-0".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::{make_dir_all, remove_tree, temp_root, write_file};

    #[test]
    fn registry_rejects_escapes_missing_weights_bad_schema_and_clamps_max_len() {
        let root = temp_root("registry-sec");
        let outside = root.join("outside");
        let models = root.join("models");
        make_dir_all(&outside).unwrap();
        make_dir_all(models.join("py-ok")).unwrap();
        write_file(outside.join("model.safetensors"), b"{}").unwrap();
        write_file(models.join("py-ok/model.safetensors"), b"{}").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, models.join("py-link")).unwrap();

        write_file(
            models.join("index.json"),
            br#"{"schema":2,"languages":{"python":{"dir":"py-ok"}}}"#,
        )
        .unwrap();
        assert!(Registry::load(&models).is_err());

        write_file(
            models.join("index.json"),
            br#"{"schema":1,"languages":{
                "python":{"dir":"py-ok","max_len":99999},
                "rust":{"dir":"../outside"},
                "go":{"dir":"/tmp"}
            }}"#,
        )
        .unwrap();
        let reg = Registry::load(&models).unwrap();
        assert_eq!(reg.languages["python"].max_len, 8192);
        assert!(!reg.languages.contains_key("rust"));

        write_file(
            models.join("index.json"),
            br#"{"schema":1,"languages":{"python":{"dir":"py-link"}}}"#,
        )
        .unwrap();
        assert!(Registry::load(&models).is_err());

        make_dir_all(models.join("py-no-weights")).unwrap();
        write_file(
            models.join("index.json"),
            br#"{"schema":1,"languages":{"python":{"dir":"py-no-weights"}}}"#,
        )
        .unwrap();
        assert!(Registry::load(&models).is_err());

        remove_tree(&root);
    }
}
