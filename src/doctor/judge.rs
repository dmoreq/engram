use std::collections::BTreeMap;
use std::path::Path;

use rusqlite::Connection;

use crate::db;

pub(super) fn judge_report_line(root: &Path, index_conn: &Connection) -> String {
    if !cfg!(feature = "judge") {
        return "  judge: disabled (built without --features judge)".to_string();
    }
    let reg = crate::query::reuse::judge::registry::Registry::discover();
    let reg_part = match &reg {
        Ok(reg) => {
            let langs: Vec<String> = reg
                .languages
                .values()
                .map(|l| format!("{} [max_len={}, t={:.2}]", l.name, l.max_len, l.threshold))
                .collect();
            format!("registry ok ({})", langs.join(", "))
        }
        Err(err) => format!("registry missing ({err})"),
    };
    let device_part = in_process_device_part();
    let (active, stale, active_by_lang) = count_embedding_stamps(index_conn, reg.as_ref().ok());
    let (eligible, eligible_by_lang) = count_eligible_symbols(index_conn, reg.as_ref().ok());
    let per_lang: Vec<String> = eligible_by_lang
        .iter()
        .map(|(lang, tot)| {
            let act = active_by_lang.get(lang).copied().unwrap_or(0);
            format!("{lang}={act}/{tot}")
        })
        .collect();
    let lang_part = if per_lang.is_empty() {
        String::new()
    } else {
        format!(" [{}]", per_lang.join(", "))
    };
    let stale_part = if stale > 0 {
        format!(", stale={stale}")
    } else {
        String::new()
    };
    let cache_path = crate::journal::judge_cache_path(root);
    let cache_part = if cache_path.is_file() {
        format!(", cache {} bytes", db::file_size(&cache_path))
    } else {
        String::new()
    };
    format!(
        "  judge: in-process (engram-judge v{}{device_part}), {reg_part}, embedded={active}/{eligible}{lang_part}{stale_part}{cache_part}",
        env!("CARGO_PKG_VERSION")
    )
}

fn count_embedding_stamps(
    conn: &Connection,
    reg: Option<&crate::query::reuse::judge::registry::Registry>,
) -> (i64, i64, BTreeMap<String, i64>) {
    let Ok(mut stmt) = conn.prepare("SELECT lang, model_stamp FROM symbol_embeddings") else {
        return (0, 0, BTreeMap::new());
    };
    let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
    else {
        return (0, 0, BTreeMap::new());
    };
    let (mut active, mut stale) = (0i64, 0i64);
    let mut by_lang: BTreeMap<String, i64> = BTreeMap::new();
    for (lang, stamp) in rows.flatten() {
        let matches = reg
            .and_then(|r| r.languages.get(&lang))
            .is_some_and(|spec| spec.model_stamp == stamp);
        if matches {
            active += 1;
            *by_lang.entry(lang).or_default() += 1;
        } else {
            stale += 1;
        }
    }
    (active, stale, by_lang)
}

fn count_eligible_symbols(
    conn: &Connection,
    reg: Option<&crate::query::reuse::judge::registry::Registry>,
) -> (i64, BTreeMap<String, i64>) {
    let Ok(mut stmt) = conn.prepare(
        "SELECT file_path, line_start, line_end, ast_flags FROM symbols
         WHERE is_test = 0 AND kind IN ('function', 'method')",
    ) else {
        return (0, BTreeMap::new());
    };
    let Ok(rows) = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, i64>(3)?.max(0) as u32,
        ))
    }) else {
        return (0, BTreeMap::new());
    };
    let mut total = 0i64;
    let mut by_lang: BTreeMap<String, i64> = BTreeMap::new();
    for (path, start, end, flags) in rows.flatten() {
        let Some(lang) = crate::query::reuse::judge::registry::language_name(
            crate::query::reuse::language_family_for(&path, flags),
        ) else {
            continue;
        };
        if let Some(r) = reg {
            if !r.languages.contains_key(lang) {
                continue;
            }
        }
        if !crate::query::reuse::judge::is_embeddable_span(start, end) {
            continue;
        }
        total += 1;
        *by_lang.entry(lang.to_string()).or_default() += 1;
    }
    (total, by_lang)
}

fn in_process_device_part() -> String {
    #[cfg(feature = "judge")]
    {
        match engram_judge::device::DeviceChoice::select(
            engram_judge::device::DevicePreference::Auto,
        ) {
            Ok(choice) => match choice.fallback_reason {
                Some(reason) if !reason.is_empty() => {
                    format!(", device={} ({reason})", choice.name)
                }
                _ => format!(", device={}", choice.name),
            },
            Err(_) => String::new(),
        }
    }
    #[cfg(not(feature = "judge"))]
    {
        String::new()
    }
}
