//! Architectural & codebase-slimming network analysis (`eg arch`).
//! Combines contracted Tarjan SCC + Greedy FAS, Robert Martin coupling,
//! DRSpaces crossing hotspots, `largest files`, and structural slimming
//! over `CsrGraph`.

use std::collections::BTreeSet;

use super::*;
use crate::query::graph_csr::CsrGraph;

mod coupling;
mod cycles;
mod diff;
mod drspaces;
mod render;
mod slim;

const CYCLE_PREVIEW: usize = 6;
const CYCLE_FOCUS_PREVIEW: usize = 64;
pub const DEFAULT_ARCH_MAX_BYTES: usize = 4096;
pub const MIN_ARCH_MAX_BYTES: usize = 256;
pub const MAX_ARCH_MAX_BYTES: usize = 32_768;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ArchFocus {
    #[default]
    All,
    Cycles,
    Coupling,
    Drspaces,
    Slim,
}

impl ArchFocus {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "all" | "" => Some(Self::All),
            "cycles" => Some(Self::Cycles),
            "coupling" => Some(Self::Coupling),
            "drspaces" => Some(Self::Drspaces),
            "slim" => Some(Self::Slim),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ArchLevel {
    #[default]
    Package,
    File,
}

impl ArchLevel {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "package" | "" => Some(Self::Package),
            "file" => Some(Self::File),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ArchOpts {
    pub focus: ArchFocus,
    pub path: Option<String>,
    pub diff: bool,
    pub staged: bool,
    pub base: Option<String>,
    pub level: ArchLevel,
    pub limit: usize,
    pub max_bytes: usize,
}

impl Default for ArchOpts {
    fn default() -> Self {
        Self {
            focus: ArchFocus::All,
            path: None,
            diff: false,
            staged: false,
            base: None,
            level: ArchLevel::Package,
            limit: 10,
            max_bytes: DEFAULT_ARCH_MAX_BYTES,
        }
    }
}

#[derive(Debug, Clone)]
pub struct FasSite {
    pub file_path: String,
    pub line: i64,
    pub src_qualname: String,
    pub dst_qualname: String,
    pub kind: &'static str,
}

#[derive(Debug, Clone)]
pub struct FasBreakEdge {
    pub src: String,
    pub dst: String,
    pub edge_count: usize,
    pub blast_radius: usize,
    pub sites: Vec<FasSite>,
}

#[derive(Debug, Clone)]
pub struct CycleFinding {
    pub members: Vec<String>,
    pub total_cross_edges: usize,
    pub fas_edges: Vec<FasBreakEdge>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CouplingKind {
    Hub,
    UnstableDep,
}

#[derive(Debug, Clone)]
pub struct CouplingFinding {
    pub kind: CouplingKind,
    pub src: String,
    pub dst: Option<String>,
    pub ca: usize,
    pub ce: usize,
    pub instability: f64,
    pub dst_instability: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct ModularityViolation {
    pub src_path: String,
    pub dst_path: String,
    pub co_count: i64,
    pub prob: f64,
}

#[derive(Debug, Clone)]
pub struct CrossingHotspot {
    pub file_path: String,
    pub churn: i64,
    pub degree: usize,
    pub max_cyclomatic: i64,
    pub score: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlimKind {
    PassThrough,
    SingleImpl,
    FeatureEnvy,
    TestOnly,
}

impl SlimKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PassThrough => "pass-through",
            Self::SingleImpl => "single-impl",
            Self::FeatureEnvy => "feature-envy",
            Self::TestOnly => "test-only",
        }
    }

    pub(super) fn rank(self) -> u8 {
        match self {
            Self::PassThrough => 0,
            Self::SingleImpl => 1,
            Self::FeatureEnvy => 2,
            Self::TestOnly => 3,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SlimFinding {
    pub kind: SlimKind,
    pub file_path: String,
    pub line: i64,
    pub qualname: String,
    pub detail: String,
    pub cut_loc: i64,
}

#[derive(Debug, Clone)]
pub struct LargeFileFinding {
    pub file_path: String,
    pub loc: i64,
    pub symbol_count: usize,
    pub max_cyclomatic: i64,
}

#[derive(Debug, Clone)]
pub struct ArchReport {
    pub prod_files: usize,
    pub prod_symbols: usize,
    pub cycles: Vec<CycleFinding>,
    pub hubs: Vec<CouplingFinding>,
    pub unstable: Vec<CouplingFinding>,
    pub hotspots: Vec<CrossingHotspot>,
    pub slim: Vec<SlimFinding>,
    pub large_files: Vec<LargeFileFinding>,
    pub potential_cut_loc: i64,
}

#[derive(Debug, Clone)]
pub(super) struct ArchDiffReport {
    pub touched_files: Vec<String>,
    pub touched_cycles: Vec<CycleFinding>,
    pub touched_unstable: Vec<CouplingFinding>,
    pub missing_cochanges: Vec<ModularityViolation>,
    pub touched_slim: Vec<SlimFinding>,
}

pub fn analyze_arch(ctx: &QueryCtx<'_>, opts: &ArchOpts) -> Result<ArchReport> {
    let csr = CsrGraph::load_cached(ctx.root, ctx.conn)?;
    analyze_arch_with_csr(&csr, opts)
}

fn analyze_arch_with_csr(csr: &CsrGraph, opts: &ArchOpts) -> Result<ArchReport> {
    let scope = match opts.path.as_deref() {
        Some(p) => {
            validate_path_scope(p, false)?;
            let norm = normalize_scope(p.trim());
            if norm.is_empty() || norm == "." {
                None
            } else {
                Some(norm.to_string())
            }
        }
        None => None,
    };
    let limit = clamp_limit(opts.limit)?;
    let prod_files = csr.files.iter().filter(|f| f.is_arch_code).count();
    let prod_symbols = cycles::count_prod_nodes(csr);

    let (cycles, (hubs, unstable), hotspots, slim_res) = if prod_files >= 500 {
        let scope_ref = scope.as_deref();
        std::thread::scope(|s| {
            let h_cycles = s.spawn(|| {
                let mut c = cycles::detect_cycles(csr, opts.level, scope_ref, limit);
                if c.is_empty() && opts.level == ArchLevel::Package && scope_ref.is_some() {
                    c = cycles::detect_cycles(csr, ArchLevel::File, scope_ref, limit);
                }
                c
            });
            let h_coupling = s.spawn(|| coupling::detect_coupling(csr, scope_ref, limit));
            let h_drspaces = s.spawn(|| drspaces::detect_drspaces(csr, scope_ref, limit));
            let slim_res = slim::detect_slim(csr, scope_ref, limit);
            (
                h_cycles.join().expect("arch cycles thread panicked"),
                h_coupling.join().expect("arch coupling thread panicked"),
                h_drspaces.join().expect("arch drspaces thread panicked"),
                slim_res,
            )
        })
    } else {
        let mut cycles = cycles::detect_cycles(csr, opts.level, scope.as_deref(), limit);
        if cycles.is_empty() && opts.level == ArchLevel::Package && scope.is_some() {
            cycles = cycles::detect_cycles(csr, ArchLevel::File, scope.as_deref(), limit);
        }
        let coupling = coupling::detect_coupling(csr, scope.as_deref(), limit);
        let hotspots = drspaces::detect_drspaces(csr, scope.as_deref(), limit);
        let slim_res = slim::detect_slim(csr, scope.as_deref(), limit);
        (cycles, coupling, hotspots, slim_res)
    };
    let (slim, potential_cut_loc) = slim_res?;
    let large_files = collect_large_files(csr, scope.as_deref(), limit);

    Ok(ArchReport {
        prod_files,
        prod_symbols,
        cycles,
        hubs,
        unstable,
        hotspots,
        slim,
        large_files,
        potential_cut_loc,
    })
}

fn collect_large_files(
    csr: &CsrGraph,
    path_scope: Option<&str>,
    limit: usize,
) -> Vec<LargeFileFinding> {
    let mut max_cc = vec![1i64; csr.files.len()];
    for n in &csr.nodes {
        if n.file_idx < max_cc.len() && n.kind != SymbolKind::Module {
            max_cc[n.file_idx] = max_cc[n.file_idx].max(n.cyclomatic);
        }
    }
    let mut out: Vec<LargeFileFinding> = csr
        .files
        .iter()
        .enumerate()
        .filter(|(_, f)| {
            f.is_arch_code
                && f.loc >= 300
                && path_scope.is_none_or(|s| f.path == s || f.path.starts_with(&format!("{s}/")))
        })
        .map(|(i, f)| LargeFileFinding {
            file_path: f.path.clone(),
            loc: f.loc,
            symbol_count: f.sym_count,
            max_cyclomatic: max_cc[i],
        })
        .collect();
    out.sort_by(|a, b| {
        b.loc
            .cmp(&a.loc)
            .then_with(|| a.file_path.cmp(&b.file_path))
    });
    out.truncate(limit);
    out
}

fn collect_referenced_paths(report: &ArchReport) -> BTreeSet<String> {
    let mut paths = BTreeSet::new();
    for c in &report.cycles {
        for f in &c.fas_edges {
            for s in &f.sites {
                paths.insert(s.file_path.clone());
            }
        }
    }
    for h in &report.hotspots {
        paths.insert(h.file_path.clone());
    }
    for s in &report.slim {
        paths.insert(s.file_path.clone());
    }
    paths.into_iter().take(50).collect()
}

pub fn run_arch(ctx: &QueryCtx<'_>, opts: ArchOpts) -> Result<LineQuery> {
    let max_bytes = opts.max_bytes.clamp(MIN_ARCH_MAX_BYTES, MAX_ARCH_MAX_BYTES);
    let csr = CsrGraph::load_cached(ctx.root, ctx.conn)?;
    // Avoid truncating global candidate lists before diff filtering drops untouched items.
    let detect_opts = if opts.diff {
        ArchOpts {
            limit: usize::MAX,
            ..opts.clone()
        }
    } else {
        opts.clone()
    };
    let report = analyze_arch_with_csr(&csr, &detect_opts)?;
    let (lines, total_items, truncated, ref_paths) = if opts.diff {
        let diff_rep = diff::analyze_diff(ctx, &csr, &opts, &report)?;
        let paths: BTreeSet<String> = diff_rep.touched_files.iter().take(50).cloned().collect();
        let (l, t, tr) = render::render_diff_report(&diff_rep, max_bytes);
        (l, t, tr, paths)
    } else {
        let paths = collect_referenced_paths(&report);
        let (l, t, tr) = render::render_report(&report, opts.focus, opts.path.is_some(), max_bytes);
        (l, t, tr, paths)
    };

    let (stale_hdr, stale) = staleness_header(ctx, &ref_paths);
    let mut out = Vec::new();
    if let Some(h) = stale_hdr {
        out.push(h);
    }
    out.extend(lines);
    let shown = out.len();
    crate::journal::record_result(
        crate::journal::OutcomeCounts::of(shown, total_items.max(shown)),
        stale,
        0,
    );
    let mut lq = LineQuery::new(out, String::new(), shown);
    lq.truncated = truncated;
    Ok(lq)
}
