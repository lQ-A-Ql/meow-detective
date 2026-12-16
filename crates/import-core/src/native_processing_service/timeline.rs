use domain::DataSourcePlatform;
use persistence_source::{SourceReadAccess, SourceWriteSession};
use serde_json::json;

use super::{result::WorkOutput, NativeProcessingError};

pub(crate) fn project(
    source: &mut SourceWriteSession,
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
    source.checkpoint_wal()?;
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
    connection: &(impl SourceReadAccess + ?Sized),
) -> Result<(u64, u64), NativeProcessingError> {
    let source = persistence_source::control::identity::source_id(connection)?.ok_or(
        NativeProcessingError::OutputUnavailable("timeline source identity"),
    )?;
    let repository = persistence_source::runtime::open_source_for_read(connection)?;
    let snapshot = repository.snapshot();
    let count = |kinds: &[&str]| -> Result<u64, NativeProcessingError> {
        kinds.iter().try_fold(0u64, |total, kind| {
            let value = repository.timeline_count_by_type(&snapshot, &source, kind, None, None)?;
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
