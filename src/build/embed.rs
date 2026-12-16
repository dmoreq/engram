//! Build-time symbol embedding carry-forward and incremental `--embed` fill.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use crate::db::{CarriedEmbedding, SymbolEmbeddingRow};
use crate::extract::{NewSymbol, SymbolKind};
use crate::query::reuse::judge::f16::encode_f16_le;
use crate::query::reuse::judge::registry::{language_name, Registry};
use crate::query::reuse::judge::{
    ensure_session, is_embeddable_span, read_safe_lines, slice_lines, JudgeSession,
};
use crate::query::reuse::{language_family, LangFamily};

pub(super) fn load_carried(old: Option<&rusqlite::Connection>) -> Vec<CarriedEmbedding> {
    old.and_then(|c| crate::db::load_carried_embeddings(c).ok())
        .unwrap_or_default()
}

pub(super) fn no_op_warning(embed: bool) -> Option<String> {
    if !embed {
        return None;
    }
    Registry::discover()
        .err()
        .map(|err| format!("eg: build --embed: judge unavailable: {err}"))
}

pub(super) fn needs_embed_fill(old: &rusqlite::Connection) -> bool {
    let Ok(registry) = Registry::discover() else {
        return false;
    };
    let Ok(mut stmt) = old.prepare(
        "SELECT s.file_path, s.line_start, s.line_end, se.lang, se.model_stamp
         FROM symbols s
         LEFT JOIN symbol_embeddings se ON se.symbol_id = s.id
         WHERE s.is_test = 0 AND s.kind IN ('function', 'method')",
    ) else {
        return false;
    };
    let Ok(rows) = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, Option<String>>(4)?,
        ))
    }) else {
        return false;
    };
    for row in rows.flatten() {
        let (file_path, start, end, se_lang, se_stamp) = row;
        if !is_embeddable_span(start, end) {
            continue;
        }
        let lf = language_family(&file_path);
        let Some(spec) = registry.get(lf) else {
            continue;
        };
        let up_to_date = se_lang.as_deref() == Some(spec.name.as_str())
            && se_stamp.as_deref() == Some(spec.model_stamp.as_str());
        if !up_to_date {
            return true;
        }
    }
    false
}

pub(super) fn plan_embeddings(
    root: &Path,
    symbols: &[NewSymbol],
    file_paths: &[String],
    sym_ids: &[i64],
    carried: &[CarriedEmbedding],
    embed: bool,
    session: &mut Option<JudgeSession>,
) -> (Vec<SymbolEmbeddingRow>, Option<String>) {
    if carried.is_empty() && !embed {
        return (Vec::new(), None);
    }
    let carried_map: HashMap<(&str, &str), &CarriedEmbedding> = carried
        .iter()
        .map(|c| ((c.file_path.as_str(), c.qualname.as_str()), c))
        .collect();
    let mut warning = if embed {
        ensure_session(session)
            .err()
            .map(|err| format!("eg: build --embed: judge unavailable: {err}"))
    } else {
        None
    };
    let registry = session
        .as_ref()
        .map(|s| s.registry().clone())
        .or_else(|| Registry::discover().ok());
    let Ok(canon_root) = std::fs::canonicalize(root) else {
        return (Vec::new(), warning);
    };

    let mut by_file: BTreeMap<usize, Vec<(&NewSymbol, i64)>> = BTreeMap::new();
    for (sym, &sym_id) in symbols.iter().zip(sym_ids.iter()) {
        if sym.is_test
            || !matches!(sym.kind, SymbolKind::Function | SymbolKind::Method)
            || !is_embeddable_span(sym.line_start as i64, sym.line_end as i64)
        {
            continue;
        }
        by_file.entry(sym.file_idx).or_default().push((sym, sym_id));
    }

    let mut out = Vec::new();
    let mut pending: Vec<(i64, LangFamily, &'static str, String, i64)> = Vec::new();
    let mut skipped = 0usize;
    let mut dropped_stamp = 0usize;
    for (file_idx, file_syms) in by_file {
        let path = &file_paths[file_idx];
        let lf = language_family(path);
        let Some(lang_name) = language_name(lf) else {
            continue;
        };
        let needs_read = embed
            || file_syms
                .iter()
                .any(|(sym, _)| carried_map.contains_key(&(path.as_str(), sym.qualname.as_str())));
        if !needs_read {
            continue;
        }
        let Some(lines) = read_safe_lines(root, &canon_root, path) else {
            continue;
        };
        for (sym, sym_id) in file_syms {
            let Some(body) = slice_lines(&lines, sym.line_start, sym.line_end) else {
                continue;
            };
            let body_hash = crate::hash::fnv1a64(body.as_bytes()) as i64;
            let carried_hit = carried_map.get(&(path.as_str(), sym.qualname.as_str()));
            let spec = registry.as_ref().and_then(|r| r.get(lf));
            if let Some(row) =
                try_carry_embedding(carried_hit.copied(), sym_id, lang_name, body_hash, spec)
            {
                out.push(row);
                continue;
            }
            if !embed {
                if let (Some(c), Some(s)) = (carried_hit, spec) {
                    if c.lang == lang_name
                        && c.body_hash == body_hash
                        && c.model_stamp != s.model_stamp
                    {
                        dropped_stamp += 1;
                    }
                }
                continue;
            }
            pending.push((sym_id, lf, lang_name, body, body_hash));
        }
    }
    if !pending.is_empty() {
        let (rows, batch_skipped) = flush_pending_embeddings(session.as_mut(), pending);
        out.extend(rows);
        skipped += batch_skipped;
    }
    if warning.is_none() && skipped > 0 {
        warning = Some(format!(
            "eg: build --embed: skipped {skipped} symbol(s) during embedding"
        ));
    }
    if warning.is_none() && dropped_stamp > 0 {
        warning = stamp_mismatch_warning(dropped_stamp);
    }
    (out, warning)
}

fn stamp_mismatch_warning(dropped_stamp: usize) -> Option<String> {
    (dropped_stamp > 0).then(|| {
        format!(
            "eg: build: dropped {dropped_stamp} cached embedding(s) due to judge model update — run eg build --embed to refresh"
        )
    })
}

fn try_carry_embedding(
    carried: Option<&CarriedEmbedding>,
    sym_id: i64,
    lang_name: &str,
    body_hash: i64,
    spec: Option<&crate::query::reuse::judge::registry::ResolvedLanguage>,
) -> Option<SymbolEmbeddingRow> {
    let c = carried?;
    let stamp_ok = spec.is_none_or(|s| s.model_stamp == c.model_stamp);
    if c.lang == lang_name && c.body_hash == body_hash && stamp_ok {
        Some(SymbolEmbeddingRow {
            symbol_id: sym_id,
            lang: c.lang.clone(),
            model_stamp: c.model_stamp.clone(),
            body_hash,
            dim: c.dim,
            vec: c.vec.clone(),
        })
    } else {
        None
    }
}

fn flush_pending_embeddings(
    session: Option<&mut JudgeSession>,
    pending: Vec<(i64, LangFamily, &'static str, String, i64)>,
) -> (Vec<SymbolEmbeddingRow>, usize) {
    let Some(sess) = session else {
        return (Vec::new(), pending.len());
    };
    let mut by_lang: BTreeMap<&'static str, Vec<(i64, LangFamily, String, i64)>> = BTreeMap::new();
    for (sym_id, lf, lang_name, body, body_hash) in pending {
        by_lang
            .entry(lang_name)
            .or_default()
            .push((sym_id, lf, body, body_hash));
    }
    let mut out = Vec::new();
    let mut skipped = 0usize;
    for (lang_name, items) in by_lang {
        let Some(spec) = sess.registry().get(items[0].1).cloned() else {
            skipped += items.len();
            continue;
        };
        for chunk in items.chunks(16) {
            let refs: Vec<&str> = chunk.iter().map(|(_, _, b, _)| b.as_str()).collect();
            if let Some(vecs) = sess.embed_batch(lang_name, &refs) {
                for ((sym_id, _, _, body_hash), vec) in chunk.iter().zip(vecs) {
                    out.push(SymbolEmbeddingRow {
                        symbol_id: *sym_id,
                        lang: lang_name.to_string(),
                        model_stamp: spec.model_stamp.clone(),
                        body_hash: *body_hash,
                        dim: vec.len() as i64,
                        vec: encode_f16_le(&vec),
                    });
                }
            } else {
                for (sym_id, lf, body, body_hash) in chunk {
                    match embed_symbol(Some(sess), *sym_id, *lf, lang_name, body, *body_hash) {
                        Some(row) => out.push(row),
                        None => skipped += 1,
                    }
                }
            }
        }
    }
    (out, skipped)
}

fn embed_symbol(
    session: Option<&mut JudgeSession>,
    sym_id: i64,
    lf: LangFamily,
    lang_name: &str,
    body: &str,
    body_hash: i64,
) -> Option<SymbolEmbeddingRow> {
    let sess = session?;
    let spec = sess.registry().get(lf).cloned()?;
    let vec = sess.embed(lang_name, body)?;
    let dim = vec.len() as i64;
    Some(SymbolEmbeddingRow {
        symbol_id: sym_id,
        lang: lang_name.to_string(),
        model_stamp: spec.model_stamp,
        body_hash,
        dim,
        vec: encode_f16_le(&vec),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamp_mismatch_emits_clear_warning() {
        assert_eq!(stamp_mismatch_warning(0), None);
        let msg = stamp_mismatch_warning(42).unwrap();
        assert!(msg.contains("dropped 42 cached embedding(s)"));
        assert!(msg.contains("eg build --embed"));
    }
}
