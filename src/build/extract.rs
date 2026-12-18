//! Fresh extraction pipeline: parallel chunked extract workers.

use super::*;

/// Parse + extract one batch of walked files on scoped workers (64 MB stacks).
/// Send); only owned extraction rows do. Files are dispatched via `AtomicUsize`
/// in descending size order to avoid tail-latency stragglers, and outputs are
/// placed back at their original `base_idx + orig_idx` positions.
pub(super) fn extract_units(
    root: &Path,
    files: &[crate::walk::WalkedFile],
    force: bool,
    cache_extractions: bool,
) -> Result<FreshExtract> {
    if files.is_empty() {
        return Ok(FreshExtract {
            rows: Vec::new(),
            extractions: Vec::new(),
            error_files: 0,
            secs: 0.0,
        });
    }
    let (mut ordered, miss_indices) = if cache_extractions {
        super::cache::split_cached(root, files, force)
    } else {
        (vec![None; files.len()], (0..files.len()).collect())
    };
    let mut extract_secs_sum = 0f64;
    if !miss_indices.is_empty() {
        let mut order = miss_indices.clone();
        order.sort_by(|&a, &b| files[b].size.cmp(&files[a].size));
        let next = std::sync::atomic::AtomicUsize::new(0);
        let workers = crate::parse::default_worker_count().min(order.len());
        if workers <= 1 {
            let (units, secs) = extract_worker(files, &order, &next)?;
            extract_secs_sum += secs;
            for (orig_idx, row, fx) in units {
                ordered[orig_idx] = Some((row, fx));
            }
        } else {
            std::thread::scope(|scope| -> Result<()> {
                let mut handles = Vec::with_capacity(workers);
                for _ in 0..workers {
                    let next = &next;
                    let order = &order;
                    let handle = std::thread::Builder::new()
                        .spawn_scoped(scope, move || extract_worker(files, order, next))?;
                    handles.push(handle);
                }
                for h in handles {
                    let (units, secs) = h
                        .join()
                        .map_err(|_| EgError::Internal("parse worker panicked".to_string()))??;
                    extract_secs_sum += secs;
                    for (orig_idx, row, fx) in units {
                        ordered[orig_idx] = Some((row, fx));
                    }
                }
                Ok(())
            })?;
        }
    }
    let mut rows = Vec::with_capacity(files.len());
    let mut extractions = Vec::with_capacity(files.len());
    let mut error_files = 0usize;
    for slot in ordered {
        let (row, fx) = slot.ok_or_else(|| EgError::Internal("missing extracted slot".into()))?;
        if row.error_nodes > 0 {
            error_files += 1;
        }
        rows.push(row);
        extractions.push(fx);
    }
    if cache_extractions {
        super::cache::update_cached(root, files, &miss_indices, &rows, &extractions);
    }
    Ok(FreshExtract {
        rows,
        extractions,
        error_files,
        secs: extract_secs_sum,
    })
}

type WorkerUnit = (usize, crate::db::FilesRow, crate::extract::FileExtraction);

fn extract_worker(
    files: &[crate::walk::WalkedFile],
    order: &[usize],
    next: &std::sync::atomic::AtomicUsize,
) -> Result<(Vec<WorkerUnit>, f64)> {
    let mut units = Vec::new();
    let mut secs = 0f64;
    let mut parser = crate::parse::ParserSlot::new();
    loop {
        let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if k >= order.len() {
            break;
        }
        let orig_idx = order[k];
        let (row, fx, one_secs) = extract_one(orig_idx, &files[orig_idx], &mut parser)?;
        secs += one_secs;
        units.push((orig_idx, row, fx));
    }
    Ok((units, secs))
}

/// Parse and extract one walked file. Returns its row, extraction, and the
/// extraction-only elapsed seconds (read and parse are excluded, as before).
fn extract_one(
    idx: usize,
    file: &crate::walk::WalkedFile,
    parser: &mut crate::parse::ParserSlot,
) -> Result<(crate::db::FilesRow, crate::extract::FileExtraction, f64)> {
    let bytes = crate::walk::read_bounded(&file.abs)?;
    // The walk allowlist guarantees a known extension; an unknown one is an
    // internal invariant break, not a silent JavaScript default.
    let lang = crate::parse::Lang::from_rel(&file.rel)
        .ok_or_else(|| EgError::Internal(format!("unsupported source extension: {}", file.rel)))?;
    let tree = parser.parse(&bytes, lang)?;
    let crate::parse::SyntaxStats {
        error_nodes,
        status,
    } = crate::parse::syntax_stats(tree.root_node());
    let e0 = Instant::now();
    let fx = crate::extract::extract_file_nodes_with_crate(
        crate::extract::FileInput {
            file_idx: idx,
            rel: &file.rel,
            lang,
            src: &bytes,
        },
        tree.root_node(),
        file.crate_name.clone(),
    );
    let secs = e0.elapsed().as_secs_f64();
    Ok((
        crate::db::FilesRow {
            rel: file.rel.clone(),
            size: file.size as i64,
            mtime: file.mtime,
            content_hash: crate::hash::fnv1a64(&bytes) as i64,
            parse_status: status,
            error_nodes,
            unresolved: 0,
            is_test: fx.is_test_file,
            churn: 0,
        },
        fx,
        secs,
    ))
}
