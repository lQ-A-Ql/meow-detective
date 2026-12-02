use domain::structure::{RunOwner, RunState};
use import_core::native_processing_service::{NativeProcessingKind, NativeProcessingResult};
use persistence_source::analysis_results::{
    read_analysis_result_with_scope, AnalysisResultRef, AnalysisResultScope,
};
use persistence_sqlite::repositories::{
    source_capability_repo::{SourceCapabilityRepo, SourceCapabilityRow},
    structure_receipt_repo::{StoredStructureReceipt, StructureReceiptRepo},
    structure_run_repo::{RunPageRequest, StructureRunRepo},
};
use serde::Deserialize;
use structure_runtime::structure_runtime::ActivityDefinition;
use transport::events::EventTopic;

use super::{worker::Work, PostImportError, PostImportRuntime};

pub(super) fn publish(
    conn: &rusqlite::Connection,
    work: &Work,
    state: RunState,
) -> Result<(), PostImportError> {
    let result = processing_result(conn, work)?;
    let row_state = match state {
        RunState::Succeeded => "ready",
        RunState::Partial => "partial",
        RunState::Cancelled => "cancelled",
        RunState::Failed | RunState::Interrupted => "failed",
        _ => return Err(PostImportError::Interrupted),
    };
    let detail = match state {
        RunState::Partial => Some("Source processing completed with incomplete results"),
        RunState::Failed => Some("Source processing failed"),
        RunState::Interrupted => Some("Source processing was interrupted"),
        RunState::Cancelled => Some("Source processing cancelled"),
        _ => None,
    };
    if let Some(row) = complete(conn, &work.row, row_state, detail, result.as_ref())? {
        status(&work.runtime, &row)?;
        if row_state == "ready" && row.capability == "timeline" {
            let result = result.ok_or(PostImportError::Interrupted)?;
            import_core::application_events::publish_application_event(
                work.runtime.events.as_deref(),
                EventTopic::TimelineUpdated,
                serde_json::json!({
                    "caseId": row.case_id,
                    "dataSourceId": row.data_source_id,
                    "eventCount": result.counts.timeline_records,
                }),
            )?;
        }
    }
    Ok(())
}

pub(super) fn status(
    runtime: &PostImportRuntime,
    row: &SourceCapabilityRow,
) -> Result<(), PostImportError> {
    import_core::application_events::publish_application_event(
        runtime.events.as_deref(),
        EventTopic::CapabilityStatusChanged,
        serde_json::json!({
            "caseId": row.case_id,
            "dataSourceId": row.data_source_id,
            "capability": row.capability,
            "state": row.state,
            "revision": row.revision,
        }),
    )?;
    Ok(())
}

fn complete(
    conn: &rusqlite::Connection,
    request: &SourceCapabilityRow,
    state: &str,
    detail: Option<&str>,
    result: Option<&NativeProcessingResult>,
) -> Result<Option<SourceCapabilityRow>, PostImportError> {
    let transaction = conn
        .unchecked_transaction()
        .map_err(persistence_sqlite::DbError::from)?;
    let rows = SourceCapabilityRepo::new(&transaction);
    let Some(current) = rows.get(
        &request.case_id,
        &request.data_source_id,
        &request.capability,
    )?
    else {
        return Ok(None);
    };
    if current.revision != request.revision
        || !matches!(current.state.as_str(), "pending" | "queued" | "running")
    {
        return Ok(None);
    }
    let mut row = current;
    row.state = state.into();
    row.phase = Some("done".into());
    row.detail = detail.map(str::to_owned);
    row.error_code = None;
    row.derived = 0;
    row.updated_at = chrono::Utc::now().to_rfc3339();
    if let Some(result) = result {
        row.progress_done = i64::try_from(result.counts.scanned_inputs)
            .map_err(|_| PostImportError::Interrupted)?;
        row.progress_total = Some(row.progress_done);
    }
    if state == "ready" {
        row.revision = row
            .revision
            .checked_add(1)
            .ok_or(PostImportError::Interrupted)?;
    }
    rows.upsert(&row)?;
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    Ok(Some(row))
}

fn processing_result(
    connection: &rusqlite::Connection,
    work: &Work,
) -> Result<Option<NativeProcessingResult>, PostImportError> {
    let runs = StructureRunRepo::new(connection);
    let mut cursor = None;
    loop {
        let page = runs.list_activities(
            &work.owner.key,
            &work.owner.attempt_id,
            RunPageRequest {
                limit: 128,
                max_bytes: 4 * 1024 * 1024,
                cursor,
            },
        )?;
        for row in page.entries {
            let definition: ActivityDefinition =
                serde_json::from_value(row.registration.definition)?;
            let activity = row.registration.activity;
            if definition.work.adapter_id != "native-processing"
                || definition
                    .subject
                    .source()
                    .map(|capture| &capture.source.source_id)
                    != Some(&work.row.data_source_id)
            {
                continue;
            }
            if let Some(receipt) = activity.output_receipt.as_deref() {
                return read_result(
                    connection,
                    &work.root,
                    &work.owner,
                    &activity.work_key,
                    receipt,
                )
                .map(Some);
            }
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            return Ok(None);
        }
    }
}

fn read_result(
    connection: &rusqlite::Connection,
    root: &std::path::Path,
    owner: &RunOwner,
    work_key: &str,
    receipt_id: &str,
) -> Result<NativeProcessingResult, PostImportError> {
    let checkpoint = StructureRunRepo::new(connection)
        .get_checkpoint(&owner.key, &owner.attempt_id, work_key, receipt_id)?
        .ok_or(PostImportError::Interrupted)?;
    let metadata: ProcessingMetadata = serde_json::from_value(checkpoint.payload)?;
    let receipt = StructureReceiptRepo::new(connection)
        .get_for_run(owner, receipt_id)?
        .ok_or(PostImportError::Interrupted)?;
    let StoredStructureReceipt::Snapshot(receipt) = receipt else {
        return Err(PostImportError::Interrupted);
    };
    let body = read_analysis_result_with_scope(
        root,
        &receipt.source_revision,
        receipt_id,
        metadata.scope,
    )?;
    if metadata.reference != body.reference || receipt != body.receipt {
        return Err(PostImportError::Interrupted);
    }
    let result: NativeProcessingResult = serde_json::from_value(body.output)?;
    if result.source_revision != receipt.source_revision
        || !matches!(
            result.kind,
            NativeProcessingKind::Artifacts
                | NativeProcessingKind::Android
                | NativeProcessingKind::Timeline
        )
    {
        return Err(PostImportError::Interrupted);
    }
    Ok(result)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProcessingMetadata {
    reference: AnalysisResultRef,
    scope: AnalysisResultScope,
}
