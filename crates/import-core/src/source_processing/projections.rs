use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use domain::{CaseId, DataSourceId, DataSourcePlatform};
use persistence_sqlite::repositories::processing_phase_repo::ProcessingPhase;
use serde_json::json;

use super::{
    outcome::DerivedFinalizationReport, phase_execution::run_cancellable_phase,
    phase_runner::ProcessingPhaseRunner,
};
use crate::{
    import_analysis::{self, SearchIndexPhaseOptions},
    timeline_projection,
};
use source_kernel::source_db;

const MAX_PERSISTED_WARNING_DETAILS: usize = 100;

pub(super) struct SearchPhaseContext<'a> {
    pub(super) case_conn: &'a rusqlite::Connection,
    pub(super) case_root: &'a Path,
    pub(super) case_id: &'a CaseId,
    pub(super) data_source_id: &'a DataSourceId,
    pub(super) platform: DataSourcePlatform,
    pub(super) cancel_token: &'a Arc<AtomicBool>,
}

pub(super) fn run_timeline_phase(
    runner: &ProcessingPhaseRunner<'_>,
    case_conn: &rusqlite::Connection,
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    cancel_token: &Arc<AtomicBool>,
    report: &mut DerivedFinalizationReport,
) {
    let timeline_identity = runner.input_fingerprint(ProcessingPhase::Timeline);
    run_cancellable_phase(
        runner,
        ProcessingPhase::Timeline,
        report,
        cancel_token,
        || {
            run_timeline_projection(
                case_conn,
                case_root,
                case_id,
                data_source_id,
                cancel_token,
                &timeline_identity,
            )
        },
    );
}

pub(super) fn run_search_phase(
    runner: &ProcessingPhaseRunner<'_>,
    context: SearchPhaseContext<'_>,
    report: &mut DerivedFinalizationReport,
) {
    run_cancellable_phase(
        runner,
        ProcessingPhase::Search,
        report,
        context.cancel_token,
        || run_search_projection(context),
    );
}

fn run_timeline_projection(
    case_conn: &rusqlite::Connection,
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    cancel_token: &Arc<AtomicBool>,
    timeline_identity: &str,
) -> Result<String, String> {
    let source = source_db::open_ready_source_by_id(case_conn, case_root, case_id, data_source_id)
        .map_err(|error| format!("Open registered source database for Timeline phase: {error}"))?;
    let platform = source.platform;
    let connection = source.connection;
    let projection = timeline_projection::materialize_file_activity_with_identity(
        &connection,
        platform,
        cancel_token,
        timeline_identity,
    )
    .map_err(|error| error.to_string())?;
    tracing::info!(
        data_source_id = %data_source_id.0,
        projection_ms = projection.elapsed_ms,
        events_and_workspace_ms = projection.events_elapsed_ms,
        graph_ms = projection.graph_elapsed_ms,
        graph_read_ms = projection.timings.graph_page.as_millis(),
        graph_nodes_ms = projection.timings.graph_nodes.as_millis(),
        graph_edges_ms = projection.timings.graph_edges.as_millis(),
        graph_commit_ms = projection.timings.graph_commit.as_millis(),
        inserted_events = projection.inserted_count,
        already_projected = projection.already_projected,
        "Timeline projection work completed"
    );
    if !projection.graph_complete {
        return Err("Timeline graph projection remains incomplete".to_string());
    }
    let (file_activity_count, analysis_event_count) = timeline_event_counts(&connection)?;
    source_db::checkpoint_source_db(&connection).map_err(|error| error.to_string())?;
    let warning_details = projection
        .warnings
        .iter()
        .take(MAX_PERSISTED_WARNING_DETAILS)
        .cloned()
        .collect::<Vec<_>>();

    Ok(json!({
        "fileActivityInsertedCount": projection.inserted_count,
        "fileActivityCount": file_activity_count,
        "analysisEventCount": analysis_event_count,
        "alreadyProjected": projection.already_projected,
        "warningCount": projection.warnings.len(),
        "warningDetails": warning_details,
        "warningDetailsTruncated": projection.warnings.len() > MAX_PERSISTED_WARNING_DETAILS,
    })
    .to_string())
}

fn run_search_projection(context: SearchPhaseContext<'_>) -> Result<String, String> {
    let source = source_db::open_ready_source_by_id(
        context.case_conn,
        context.case_root,
        context.case_id,
        context.data_source_id,
    )
    .map_err(|error| format!("Resolve registered source database for Search phase: {error}"))?;
    drop(source.connection);
    let db_path = source_db::registered_source_db_path(
        context.case_conn,
        context.case_root,
        context.data_source_id,
    )
    .map_err(|error| format!("Resolve registered source DB path for Search phase: {error}"))?;
    let index_dir = source_db::registered_source_index_dir(
        context.case_conn,
        context.case_root,
        context.data_source_id,
    )
    .map_err(|error| format!("Resolve registered search index path: {error}"))?;
    let stats = import_analysis::run_search_index_phase(SearchIndexPhaseOptions {
        publication_lease: None,
        case_root: context.case_root.to_path_buf(),
        db_path,
        data_source_id: context.data_source_id.clone(),
        platform: context.platform,
        index_dir,
        cancel_token: context.cancel_token.clone(),
    })
    .map_err(|error| error.to_string())?;

    Ok(json!({
        "eligibleCount": stats.eligible_count,
        "indexedCount": stats.indexed_count,
        "skippedCount": stats.skipped_count,
        "failedCount": stats.failed_count,
    })
    .to_string())
}

pub(super) fn timeline_event_counts(
    connection: &rusqlite::Connection,
) -> Result<(u64, u64), String> {
    let source_id: String = connection
        .query_row(
            "SELECT id FROM data_sources ORDER BY id LIMIT 1",
            [],
            |row| row.get(0),
        )
        .map_err(|error| format!("Count Timeline phase source: {error}"))?;
    let store = persistence_source::detail::open_store(connection)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "Fjall source storage is unavailable".to_owned())?;
    let repository =
        persistence_source::fjall::TimelineRecordStore::from_source_store((*store).clone());
    let snapshot = repository.read_snapshot();
    let count = |kinds: &[&str]| -> Result<u64, String> {
        kinds.iter().try_fold(0u64, |total, kind| {
            let value = repository
                .count_by_type(&snapshot, &source_id, kind, None, None)
                .map_err(|error| error.to_string())?;
            total
                .checked_add(value)
                .ok_or_else(|| "Timeline phase count overflow".to_string())
        })
    };
    let file = count(&[
        "FILE_CREATED",
        "FILE_MODIFIED",
        "FILE_ACCESSED",
        "FILE_DELETED",
    ])?;
    let system = count(&[
        "REGISTRY_HIVE_LAST_WRITE",
        "REGISTRY_SAM_LAST_LOGIN",
        "REGISTRY_SAM_PASSWORD_LAST_SET",
        "REGISTRY_SYSTEM_SHUTDOWN",
        "FILE_EXECUTED",
    ])?;
    Ok((file, system))
}
