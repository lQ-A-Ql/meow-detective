use domain::DataSourcePlatform;
use persistence_source::fjall::TimelineRecordStore;
use serde_json::json;

use super::{result::WorkOutput, NativeProcessingError};

pub(crate) fn project(
    source: &rusqlite::Connection,
    platform: DataSourcePlatform,
    cancel: &std::sync::atomic::AtomicBool,
    policy: super::TimelineProjectionPolicy,
    progress: Option<&crate::timeline_projection::TimelineProgressCallback<'_>>,
) -> Result<WorkOutput, NativeProcessingError> {
    let stats = crate::timeline_projection::materialize_file_activity_with_progress(
        source, platform, cancel, policy, progress,
    )?;
    if !stats.graph_complete {
        return Err(NativeProcessingError::OutputUnavailable(
            "timeline graph projection",
        ));
    }
    let (file_count, analysis_count) = event_counts(source)?;
    persistence_source::control::checkpoint_source_db(source)?;
    let warning_details = stats.warnings.iter().take(100).cloned().collect::<Vec<_>>();
    let mut output = WorkOutput::new(json!({
        "fileActivityInsertedCount": stats.inserted_count, "fileActivityCount": file_count,
        "analysisEventCount": analysis_count, "alreadyProjected": stats.already_projected,
        "warningCount": stats.warnings.len(), "warningDetails": warning_details,
        "warningDetailsTruncated": stats.warnings.len() > 100,
        "producer": "macb-only-timeline-v2",
        "projectionPolicy":{"workspaceKiB":policy.workspace_kib},
    }));
    output.diagnostics = stats.warnings;
    Ok(output)
}

pub(crate) fn event_counts(
    connection: &rusqlite::Connection,
) -> Result<(u64, u64), NativeProcessingError> {
    let source = persistence_source::control::identity::source_id(connection)?.ok_or(
        NativeProcessingError::OutputUnavailable("timeline source identity"),
    )?;
    let store = persistence_source::runtime::require_source_store(connection)?;
    let repository = TimelineRecordStore::from_source_store((*store).clone());
    let snapshot = repository.read_snapshot();
    let count = |kinds: &[&str]| -> Result<u64, NativeProcessingError> {
        kinds.iter().try_fold(0u64, |total, kind| {
            let value = repository
                .count_by_type(&snapshot, &source, kind, None, None)
                .map_err(persistence_source::runtime::StorageRuntimeError::from)?;
            total
                .checked_add(value)
                .ok_or(NativeProcessingError::CountOverflow)
        })
    };
    Ok((
        count(&[
            "FILE_CREATED",
            "FILE_MODIFIED",
            "FILE_ACCESSED",
            "FILE_DELETED",
        ])?,
        count(&[
            "REGISTRY_HIVE_LAST_WRITE",
            "REGISTRY_SAM_LAST_LOGIN",
            "REGISTRY_SAM_PASSWORD_LAST_SET",
            "REGISTRY_SYSTEM_SHUTDOWN",
            "FILE_EXECUTED",
        ])?,
    ))
}

#[cfg(test)]
#[path = "../../tests/unit/native_processing_timeline.rs"]
mod tests;
