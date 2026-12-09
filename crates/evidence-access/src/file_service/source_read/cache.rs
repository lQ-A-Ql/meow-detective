//! cache support for source-bound reads.
use super::*;
pub(super) fn cache_preview_descriptor(
    cache: &mut BoundedCache<String, Value>,
    key: &str,
    value: &Value,
) {
    cache.insert(key.to_string(), value.clone());
}

pub(super) fn cache_partition_candidates(
    cache: &mut BoundedCache<usize, Vec<crate::file_service::viewer::PreviewPartitionCandidate>>,
    partition_index: usize,
    candidates: Vec<crate::file_service::viewer::PreviewPartitionCandidate>,
) {
    cache.insert(partition_index, candidates);
}
