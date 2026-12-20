//! Ranked-memory model: saturating BM25 scoring, ref coverage, recency,
//! store prior, health adjustment, and deterministic rendering.

const W_LEX: f64 = 0.50;
const W_REF: f64 = 0.30;
const W_REC: f64 = 0.20;
const W_SEM: f64 = 0.35;
pub const SEM_ADMIT_FLOOR: f64 = 0.42;
const MAX_GRAPH_BOOST: f64 = 0.20;
const LOCAL_PRIOR: f64 = 0.12;
const BROKEN_PENALTY: f64 = -0.15;

/// One candidate row with its raw signals.
pub struct Candidate {
    pub row: crate::db::MemRow,
    pub lex_raw: Option<f64>,
    pub ref_cov: f64,
    pub graph_boost: f64,
    pub sem_cos: Option<f64>,
    pub age_days: f64,
    pub score: f64,
    pub is_global: bool,
    pub is_broken: bool,
}

/// Filter to admitted candidates (`lex_raw.is_some() || ref_cov > 0.0 || graph_boost > 0.0 || sem_cos >= SEM_ADMIT_FLOOR`),
/// score with saturating BM25 + ref coverage + recency + semantic cosine + graph boost + store prior +
/// health adjustment, and sort deterministically.
pub fn fuse(mut candidates: Vec<Candidate>) -> Vec<Candidate> {
    candidates.retain(|c| {
        c.lex_raw.is_some()
            || c.ref_cov > 0.0
            || c.graph_boost > 0.0
            || c.sem_cos.is_some_and(|s| s >= SEM_ADMIT_FLOOR)
    });
    for c in &mut candidates {
        let lex = c.lex_raw.map_or(0.0, |bm25| {
            let a = bm25.abs();
            a / (a + 4.0)
        });
        let rec = 1.0 / (1.0 + c.age_days / 14.0);
        let sem = c.sem_cos.unwrap_or(0.0).clamp(0.0, 1.0);
        let graph = c.graph_boost.clamp(0.0, MAX_GRAPH_BOOST);
        let store_prior = if !c.is_global { LOCAL_PRIOR } else { 0.0 };
        let health_adj = if !c.is_global && c.is_broken {
            BROKEN_PENALTY
        } else {
            0.0
        };
        c.score = W_LEX * lex
            + W_REF * c.ref_cov
            + W_REC * rec
            + W_SEM * sem
            + graph
            + store_prior
            + health_adj;
    }
    candidates.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then((!b.is_global).cmp(&(!a.is_global)))
            .then(b.row.updated_at.cmp(&a.row.updated_at))
            .then(a.row.key.cmp(&b.row.key))
    });
    candidates
}

// ---------------------------------------------------------------------------
// Rendering (shared bytes for CLI and MCP).
// ---------------------------------------------------------------------------

/// One note row header line: `key=<key> r<rev> <kind> <updated_at>`.
pub fn render_row_header(row: &crate::db::MemRow) -> String {
    format!(
        "key={} r{} {} {}",
        row.key, row.rev, row.kind, row.updated_at
    )
}

pub fn render_row_tagged(row: &crate::db::MemRow, tag: &str) -> String {
    let mut out = render_row_header(row);
    out.push_str(tag);
    for line in row.body.lines() {
        out.push_str(&format!("\n  {line}"));
    }
    out
}

pub fn render_row_compact(row: &crate::db::MemRow, overflow_prefix: bool, tag: &str) -> String {
    let prefix = if overflow_prefix { "+ " } else { "" };
    if row.kind == "directive" {
        return format!(
            "{prefix}{}{tag}",
            crate::memory::directive::render_directive_card(row)
        );
    }
    let refs_lbl = if row.refs.is_empty() { "-" } else { &row.refs };
    let first_raw = row
        .body
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let first_line: String = if first_raw.chars().count() > 100 {
        let mut s: String = first_raw.chars().take(97).collect();
        s.push_str("...");
        s
    } else {
        first_raw.to_string()
    };
    format!(
        "{prefix}key={} [{}]{} ({}B) refs={}: {}",
        row.key,
        row.kind,
        tag,
        row.body.len(),
        refs_lbl,
        first_line
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_cand(id: i64, lex_raw: Option<f64>, ref_cov: f64, is_global: bool) -> Candidate {
        Candidate {
            row: crate::db::MemRow {
                id,
                key: format!("k{id}"),
                rev: 1,
                kind: "fact".into(),
                session: String::new(),
                body: "b".into(),
                tags: String::new(),
                refs: String::new(),
                source: "cli".into(),
                created_at: 100,
                updated_at: 100,
                anchored_at: 100,
            },
            lex_raw,
            ref_cov,
            graph_boost: 0.0,
            sem_cos: None,
            age_days: 0.0,
            score: 0.0,
            is_global,
            is_broken: false,
        }
    }

    #[test]
    fn graph_boost_admits_associative_local_candidate_below_direct_hit() {
        let mut assoc = mk_cand(1, None, 0.0, false);
        assoc.graph_boost = 0.20;
        let direct = mk_cand(2, Some(-4.0), 0.5, false);
        let fused = fuse(vec![assoc, direct]);
        assert_eq!(fused.len(), 2);
        assert_eq!(fused[0].row.id, 2);
        assert_eq!(fused[1].row.id, 1);
    }

    #[test]
    fn admission_filter_drops_unmatched_and_saturates_bm25() {
        let fused = fuse(vec![
            mk_cand(1, Some(-5.0), 0.0, false),
            mk_cand(2, Some(-1.0), 0.0, false),
            mk_cand(3, None, 0.0, false),
        ]);
        assert_eq!(fused.len(), 2);
        assert_eq!(fused[0].row.id, 1);
        assert_eq!(fused[1].row.id, 2);
    }

    #[test]
    fn local_prior_beats_equal_global_candidate() {
        let fused = fuse(vec![
            mk_cand(1, Some(-2.0), 0.5, true),
            mk_cand(2, Some(-2.0), 0.5, false),
        ]);
        assert_eq!(fused[0].row.id, 2);
    }

    #[test]
    fn sem_cos_admits_semantic_only_candidate_above_floor() {
        let mut sem_hit = mk_cand(1, None, 0.0, false);
        sem_hit.sem_cos = Some(0.75);
        let mut sem_miss = mk_cand(2, None, 0.0, false);
        sem_miss.sem_cos = Some(0.30);
        let fused = fuse(vec![sem_hit, sem_miss]);
        assert_eq!(fused.len(), 1);
        assert_eq!(fused[0].row.id, 1);
    }
}
