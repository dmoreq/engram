//! Parallel call-site resolution over immutable resolution tables.

use super::calls::{raw_resolve_call, source_symbol_idx};
use super::*;

pub(super) type FileCallOutcomes = Vec<(usize, Outcome, Option<String>)>;

pub(super) fn resolve_all_calls(
    t_ref: &Tables,
    all_calls: &[Vec<CallSite>],
) -> Vec<FileCallOutcomes> {
    let num_threads = crate::parse::default_worker_count()
        .min(8)
        .min(all_calls.len());
    if all_calls.len() < 16 || num_threads <= 1 {
        return all_calls
            .iter()
            .enumerate()
            .map(|(fi, calls)| resolve_file_calls(t_ref, fi, calls))
            .collect();
    }
    let chunk_size = all_calls.len().div_ceil(num_threads);
    std::thread::scope(|s| {
        let handles: Vec<_> = all_calls
            .chunks(chunk_size)
            .enumerate()
            .map(|(ci, chunk)| {
                let base_fi = ci * chunk_size;
                s.spawn(move || {
                    chunk
                        .iter()
                        .enumerate()
                        .map(|(offset, calls)| resolve_file_calls(t_ref, base_fi + offset, calls))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let mut merged = Vec::with_capacity(all_calls.len());
        for h in handles {
            merged.extend(h.join().expect("resolve_call_sites worker panicked"));
        }
        merged
    })
}

fn resolve_file_calls(t_ref: &Tables, fi: usize, calls: &[CallSite]) -> FileCallOutcomes {
    let fctx = &t_ref.file_ctx[fi];
    calls
        .iter()
        .map(|site| {
            let (outcome, receiver_class) = raw_resolve_call(t_ref, fi, site);
            let src_idx = source_symbol_idx(t_ref, fctx, site);
            (src_idx, outcome, receiver_class)
        })
        .collect()
}
