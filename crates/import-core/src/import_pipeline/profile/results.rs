use domain::import::{PartialResult, PartialResultKind, ResultFreshness};

pub(crate) fn catalog_merge_results(scope_id: &str, rows: u64) -> Vec<PartialResult> {
    [
        (PartialResultKind::FileRows, "files:rows"),
        (PartialResultKind::FileTree, "files:tree"),
    ]
    .into_iter()
    .map(|(kind, key_prefix)| PartialResult {
        kind,
        scope_id: scope_id.into(),
        ready_count: rows,
        total_estimate: Some(rows),
        query_key: format!("{key_prefix}:{scope_id}"),
        freshness: ResultFreshness::Ready,
    })
    .collect()
}
