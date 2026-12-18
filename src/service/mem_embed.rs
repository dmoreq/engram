//! Memory note embedding and semantic query scoring helpers shared by
//! `mem_write`, `mem_import`, `mem_query`, and `mem_ops`.

pub(super) fn embed_missing_memories(
    conn: &rusqlite::Connection,
    judge: &mut Option<crate::query::reuse::judge::JudgeSession>,
) {
    #[cfg(feature = "judge")]
    {
        use crate::query::reuse::judge::client::EmbedTaskKind;
        use crate::query::reuse::judge::ensure_session;
        use crate::query::reuse::judge::f16::encode_f16_le;

        let Ok(sess) = ensure_session(judge) else {
            return;
        };
        let lang = sess.registry().core().default_language().to_string();
        let Some(stamp) = sess
            .registry()
            .languages
            .get(&lang)
            .map(|l| l.model_stamp.clone())
        else {
            return;
        };
        let Ok(rows) = crate::db::load_unembedded_memory_rows(conn, &stamp) else {
            return;
        };
        if rows.is_empty() {
            return;
        }
        for chunk in rows.chunks(32) {
            let texts: Vec<&str> = chunk.iter().map(|(_, _, t)| t.as_str()).collect();
            let Some(vecs) = sess.embed_batch_with_task(&lang, EmbedTaskKind::Memory, &texts)
            else {
                break;
            };
            for ((id, hash, _), vec) in chunk.iter().zip(vecs) {
                let bytes = encode_f16_le(&vec);
                let _ = crate::db::upsert_memory_embedding(
                    conn,
                    *id,
                    &stamp,
                    *hash,
                    vec.len() as i64,
                    &bytes,
                );
            }
        }
    }
    #[cfg(not(feature = "judge"))]
    let _ = (conn, judge);
}

pub(super) fn embed_query_vector(
    joined_terms: &str,
    judge: &mut Option<crate::query::reuse::judge::JudgeSession>,
) -> Option<(Vec<f32>, String)> {
    #[cfg(feature = "judge")]
    {
        use crate::query::reuse::judge::client::EmbedTaskKind;
        use crate::query::reuse::judge::ensure_session;

        let sess = ensure_session(judge).ok()?;
        let lang = sess.registry().core().default_language().to_string();
        let stamp = sess.registry().languages.get(&lang)?.model_stamp.clone();
        let vec = sess.embed_with_task(&lang, EmbedTaskKind::Query, joined_terms)?;
        Some((vec, stamp))
    }
    #[cfg(not(feature = "judge"))]
    {
        let _ = (joined_terms, judge);
        None
    }
}

pub(super) fn semantic_memory_candidates(
    conn: &rusqlite::Connection,
    q_vec: &[f32],
    stamp: &str,
) -> std::collections::HashMap<i64, f64> {
    #[cfg(feature = "judge")]
    {
        use crate::query::reuse::judge::f16::dot_f32_f16_le;

        let Ok(rows) = crate::db::load_memory_embeddings(conn, stamp) else {
            return std::collections::HashMap::new();
        };
        rows.into_iter()
            .map(|(id, blob)| (id, f64::from(dot_f32_f16_le(q_vec, &blob))))
            .collect()
    }
    #[cfg(not(feature = "judge"))]
    {
        let _ = (conn, q_vec, stamp);
        std::collections::HashMap::new()
    }
}
