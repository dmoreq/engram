use super::super::*;

/// Shared cap, journal, and stderr contract for the two mem query modes.
/// `rendered` holds exactly `shown` rows; `total` drives the cap footer.
pub(super) fn render_mem_list(
    rendered: &[String],
    total: usize,
    shown: usize,
    max_bytes: Option<usize>,
) -> ArmOut {
    let mut stdout = String::new();
    stdout.push_str(crate::memory::MEMORY_CAVEAT);
    stdout.push('\n');

    let mut kept = rendered.len();
    let mut budget_capped = false;
    if let Some(budget) = max_bytes {
        let mut full_len = stdout.len() + rendered.iter().map(|l| l.len() + 1).sum::<usize>();
        if total > shown {
            if let Some(cap) = crate::query::cap_line(shown, total, "") {
                full_len += cap.len() + 1;
            }
        }
        if full_len > budget {
            budget_capped = true;
            kept = 0;
            let mut used = stdout.len();
            for (i, line) in rendered.iter().enumerate() {
                let footer_len = format!("[budget capped: {} of {total} notes]\n", i + 1).len();
                if used + line.len() + 1 + footer_len <= budget {
                    used += line.len() + 1;
                    kept = i + 1;
                } else {
                    break;
                }
            }
        }
    }

    for line in &rendered[..kept] {
        stdout.push_str(line);
        stdout.push('\n');
    }
    if budget_capped {
        stdout.push_str(&format!("[budget capped: {kept} of {total} notes]\n"));
    } else if total > shown {
        stdout.push_str(&crate::query::cap_line(shown, total, "").unwrap_or_default());
        stdout.push('\n');
    }
    let final_shown = if budget_capped { kept } else { shown };
    crate::journal::record_result(
        crate::journal::OutcomeCounts::of(final_shown, total),
        false,
        0,
    );
    let stderr = if budget_capped {
        String::new()
    } else {
        crate::query::cap_stderr(final_shown, total)
    };
    ArmOut::plain(stdout, stderr)
}

/// One mem get hit: journal, the caveat, the tagged row, optional per-ref
/// status markers, and the revision count (`tag` is the store marker).
pub(in crate::service) fn render_mem_hit(
    row: &crate::db::MemRow,
    tag: &str,
    revs: i64,
    ref_statuses: &[(String, crate::db::RefStatus)],
) -> ArmOut {
    crate::journal::record_result(crate::journal::OutcomeCounts::uniform(1), false, 0);
    let mut refs_line = String::new();
    if !ref_statuses.is_empty() {
        let formatted: Vec<String> = ref_statuses
            .iter()
            .map(|(r, st)| match st {
                crate::db::RefStatus::Valid => r.clone(),
                crate::db::RefStatus::Modified => format!("{r} [modified]"),
                crate::db::RefStatus::Broken => format!("{r} [broken]"),
                crate::db::RefStatus::Unverified => format!("{r} [unverified]"),
            })
            .collect();
        refs_line = format!("refs: {}\n", formatted.join(" "));
    }
    ArmOut::plain(
        format!(
            "{}\n{}\n{}revs: {}\n",
            crate::memory::MEMORY_CAVEAT,
            crate::memory::render_row_tagged(row, tag),
            refs_line,
            revs
        ),
        String::new(),
    )
}
