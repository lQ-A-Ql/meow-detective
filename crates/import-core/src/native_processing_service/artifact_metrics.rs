use analysis_core::analysis_service::AnalysisExtractionExecution;
use serde_json::json;

use super::NativeProcessingError;

pub(super) fn output(
    execution: &AnalysisExtractionExecution,
) -> Result<serde_json::Value, NativeProcessingError> {
    let mut details = serde_json::to_value(&execution.dto)?;
    let metrics = json!({
        "discoveryElapsedMs": execution.discovery_elapsed_ms,
        "processingElapsedMs": execution.processing_elapsed_ms,
        "processingRowsPerSec": rate(execution.dto.scanned_count, execution.processing_elapsed_ms),
        "sourceReadCount": execution.source_read_count,
        "sourceReadElapsedMs": execution.source_read_elapsed_ms,
        "sourceReadAvgMicros": average(execution.source_read_elapsed_ms, execution.source_read_count),
        "filesystemOpenOperations": execution.filesystem_read_metrics.filesystem_open_operations,
        "filesystemMetadataCacheHits": execution.filesystem_read_metrics.metadata_cache_hits,
        "filesystemMetadataCacheMisses": execution.filesystem_read_metrics.metadata_cache_misses,
        "filesystemEvidenceReadOperations": execution.filesystem_read_metrics.evidence_read_operations,
        "filesystemEvidenceBytesRead": execution.filesystem_read_metrics.evidence_bytes_read,
        "radosVerifiedCacheHits": execution.rados_read_metrics.verified_cache_hits,
        "radosVerifiedCacheMisses": execution.rados_read_metrics.verified_cache_misses,
        "radosPlanCacheHits": execution.rados_read_metrics.plan_cache_hits,
        "radosPlanCacheMisses": execution.rados_read_metrics.plan_cache_misses,
        "radosPlanLookupElapsedMicros": execution.rados_read_metrics.plan_lookup_elapsed_micros,
        "radosReadPlanSessionInitializations": execution.rados_read_metrics.read_plan_session_initializations,
        "radosReadPlanSessionElapsedMicros": execution.rados_read_metrics.read_plan_session_elapsed_micros,
        "radosReplicaDeviceReads": execution.rados_read_metrics.replica_device_reads,
        "radosReplicaDeviceBytes": execution.rados_read_metrics.replica_device_bytes,
        "radosReplicaDeviceElapsedMicros": execution.rados_read_metrics.replica_device_elapsed_micros,
        "persistenceElapsedMs": execution.persistence_elapsed_ms,
        "rssMb": source_kernel::runtime_resources::current_rss_mb(),
        "peakRssMb": source_kernel::runtime_resources::peak_rss_mb(),
        "warningCount": execution.dto.warnings.len(),
        "warningDetails": execution.dto.warnings.iter().take(100).collect::<Vec<_>>(),
        "warningDetailsTruncated": execution.dto.warnings.len() > 100,
        "plugins": execution.plugin_loads.iter().map(|plugin| {
            serde_json::json!({"pluginId": plugin.plugin_id(), "pluginVersion": plugin.plugin_version()})
        }).collect::<Vec<_>>(),
        "pluginPolicy": execution.plugin_policy_identity(),
    });
    details
        .as_object_mut()
        .ok_or(NativeProcessingError::InvalidRequest("extraction result"))?
        .extend(
            metrics
                .as_object()
                .ok_or(NativeProcessingError::InvalidRequest("extraction metrics"))?
                .clone(),
        );
    Ok(details)
}

fn rate(count: u64, elapsed_ms: u64) -> u64 {
    count
        .saturating_mul(1000)
        .saturating_add(elapsed_ms / 2)
        .checked_div(elapsed_ms)
        .unwrap_or(count)
}

fn average(elapsed_ms: u64, count: u64) -> u64 {
    elapsed_ms
        .saturating_mul(1000)
        .saturating_add(count / 2)
        .checked_div(count)
        .unwrap_or(0)
}
