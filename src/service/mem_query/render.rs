use super::super::*;

/// Shared cap, journal, and stderr contract for the two mem query modes.
/// `items` holds `(full_card, summary_card)` for `shown` rows; `total` drives
/// the cap footer.
pub(super) fn render_mem_list(
    items: &[(String, String)],
    total: usize,
    shown: usize,
    max_bytes: Option<usize>,
    compact: bool,
    directives_block: &str,
) -> ArmOut {
    let mut stdout = String::new();
    stdout.push_str(crate::memory::MEMORY_CAVEAT);
    stdout.push('\n');

    let items_budget = match (max_bytes, directives_block.is_empty()) {
        (Some(b), false) if b >= 512 && directives_block.len() < b / 2 => {
            Some(b - (directives_block.len() + 1))
        }
        (other, _) => other,
    };

    let (final_shown, budget_capped) = if compact {
        render_compact_items(&mut stdout, items, total, shown, items_budget)
    } else {
        render_adaptive_items(&mut stdout, items, total, shown, items_budget)
    };

    if !directives_block.is_empty() {
        let fits = max_bytes.is_none_or(|b| stdout.len() + directives_block.len() < b);
        if fits {
            stdout.push_str(directives_block);
            stdout.push('\n');
        }
    }

    let stale = items.iter().take(final_shown).any(|(full, summary)| {
        full.lines()
            .next()
            .is_some_and(|h| h.contains("[stale-ref]"))
            || summary
                .lines()
                .next()
                .is_some_and(|h| h.contains("[stale-ref]"))
    });
    let mem_keys: Vec<String> = stdout
        .lines()
        .filter_map(|line| {
            let after = line.split("key=").nth(1)?;
            after.split_whitespace().next().map(str::to_string)
        })
        .collect();
    crate::journal::set_mem_keys(mem_keys, "query");
    crate::journal::record_result(
        crate::journal::OutcomeCounts::of(final_shown, total),
        stale,
        0,
    );
    let stderr = if budget_capped {
        String::new()
    } else {
        crate::query::cap_stderr(final_shown, total)
    };
    ArmOut::plain(stdout, stderr)
}

fn render_compact_items(
    stdout: &mut String,
    items: &[(String, String)],
    total: usize,
    shown: usize,
    max_bytes: Option<usize>,
) -> (usize, bool) {
    let mut kept = items.len();
    let mut budget_capped = false;
    if let Some(budget) = max_bytes {
        let mut full_len = stdout.len() + items.iter().map(|(_, s)| s.len() + 1).sum::<usize>();
        if total > shown {
            if let Some(cap) = crate::query::cap_line(shown, total, "") {
                full_len += cap.len() + 1;
            }
        }
        if full_len > budget {
            budget_capped = true;
            kept = 0;
            let mut used = stdout.len();
            for (i, (_, line)) in items.iter().enumerate() {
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
    for (_, line) in &items[..kept] {
        stdout.push_str(line);
        stdout.push('\n');
    }
    if budget_capped {
        stdout.push_str(&format!("[budget capped: {kept} of {total} notes]\n"));
    } else if total > shown {
        stdout.push_str(&crate::query::cap_line(shown, total, "").unwrap_or_default());
        stdout.push('\n');
    }
    (if budget_capped { kept } else { shown }, budget_capped)
}

fn short_budget_footer(full_kept: usize, summary_kept: usize, total: usize) -> String {
    format!("[budget capped: {full_kept} full + {summary_kept} summary of {total} notes]\n")
}

fn long_budget_footer(full_kept: usize, summary_kept: usize, total: usize) -> String {
    format!(
        "[budget capped: {full_kept} full + {summary_kept} summary of {total} notes — run eg mem get <key>]\n"
    )
}

fn render_adaptive_items(
    stdout: &mut String,
    items: &[(String, String)],
    total: usize,
    shown: usize,
    max_bytes: Option<usize>,
) -> (usize, bool) {
    let fits = max_bytes.is_none_or(|budget| {
        let mut full_len = stdout.len() + items.iter().map(|(f, _)| f.len() + 1).sum::<usize>();
        if total > shown {
            if let Some(cap) = crate::query::cap_line(shown, total, "") {
                full_len += cap.len() + 1;
            }
        }
        full_len <= budget
    });
    if fits {
        for (full, _) in items {
            stdout.push_str(full);
            stdout.push('\n');
        }
        if total > shown {
            stdout.push_str(&crate::query::cap_line(shown, total, "").unwrap_or_default());
            stdout.push('\n');
        }
        return (shown, false);
    }
    // `fits` is always true without a budget, so a budget exists below.
    let Some(budget) = max_bytes else {
        return (shown, false);
    };

    let mut used = stdout.len();
    let mut full_kept = 0usize;
    for (i, (full, _)) in items.iter().enumerate() {
        let footer_len = short_budget_footer(i + 1, 0, total).len();
        if used + full.len() + 1 + footer_len <= budget {
            used += full.len() + 1;
            full_kept = i + 1;
        } else {
            break;
        }
    }

    let mut summary_kept = 0usize;
    for (i, (_, summary)) in items[full_kept..].iter().enumerate() {
        let line_len = 2 + summary.len() + 1;
        let footer_len = short_budget_footer(full_kept, i + 1, total).len();
        if used + line_len + footer_len <= budget {
            used += line_len;
            summary_kept = i + 1;
        } else {
            break;
        }
    }

    for (full, _) in &items[..full_kept] {
        stdout.push_str(full);
        stdout.push('\n');
    }
    for (_, summary) in &items[full_kept..full_kept + summary_kept] {
        stdout.push_str("+ ");
        stdout.push_str(summary);
        stdout.push('\n');
    }
    let long_footer = long_budget_footer(full_kept, summary_kept, total);
    let short_footer = short_budget_footer(full_kept, summary_kept, total);
    if used + long_footer.len() <= budget {
        stdout.push_str(&long_footer);
    } else if used + short_footer.len() <= budget {
        stdout.push_str(&short_footer);
    } else if used + "[budget capped]\n".len() <= budget {
        stdout.push_str("[budget capped]\n");
    }
    (full_kept + summary_kept, true)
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
