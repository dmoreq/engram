use std::path::{Path, PathBuf};

pub(crate) fn embed_status_path(root: &Path) -> PathBuf {
    crate::db::eg_dir(root).join("embed-status.json")
}

/// Best-effort write of `.engram/embed-status.json` (`<= 256` bytes target).
pub(crate) fn write_embed_status(root: &Path, payload: &serde_json::Value) {
    if crate::db::reject_symlink(&crate::db::eg_dir(root), ".engram directory").is_err() {
        return;
    }
    let path = embed_status_path(root);
    if crate::db::reject_symlink(&path, "embed status").is_err() {
        return;
    }
    if let Ok(mut bytes) = serde_json::to_vec(payload) {
        bytes.push(b'\n');
        let _ = super::atomic_write_file(&path, &bytes);
    }
}
