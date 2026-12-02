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

pub(super) fn active(conn: &rusqlite::Connection, work: &Work) -> Result<(), PostImportError> {
    let transaction =
        rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)
            .map_err(persistence_sqlite::DbError::from)?;
    let run = StructureRunRepo::new(&transaction)
        .get(&work.owner.key)?
        .ok_or(PostImportError::Interrupted)?;
    if run.registration.owner != work.owner {
        return Err(PostImportError::Interrupted);
    }
    if !matches!(run.state, RunState::Queued | RunState::Running) {
        return Ok(());
    }
    let state = run.state.as_str();
    if SourceCapabilityRepo::new(&transaction)
        .get(&work.owner.key.case_id, &work.source, work.kind.wire())?
        .is_some_and(|row| row.state == state)
    {
        return Ok(());
    }
    let row = project(&transaction, work, run.state, state, None, None)?;
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    status(&work.runtime, &row)
}

pub(super) fn publish(
    conn: &rusqlite::Connection,
    work: &Work,
    state: RunState,
) -> Result<(), PostImportError> {
    let result = processing_result(conn, work)?;
    let row_state = match (state, result.as_ref()) {
        (RunState::Succeeded | RunState::Partial, Some(result)) => {
            if result.is_complete() {
                "ready"
            } else {
                "partial"
            }
        }
        (RunState::Succeeded, None) => return Err(PostImportError::Interrupted),
        (RunState::Partial, None) => "partial",
        (RunState::Cancelled, _) => "cancelled",
        (RunState::Failed | RunState::Interrupted, _) => "failed",
        _ => return Err(PostImportError::Interrupted),
    };
    let detail = match state {
        RunState::Partial => Some("Source processing completed with incomplete results"),
        RunState::Failed => Some("Source processing failed"),
        RunState::Interrupted => Some("Source processing was interrupted"),
        RunState::Cancelled => Some("Source processing cancelled"),
        _ => None,
    };
    let transaction =
        rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)
            .map_err(persistence_sqlite::DbError::from)?;
    let row = project(
        &transaction,
        work,
        state,
        row_state,
        detail,
        result.as_ref(),
    )?;
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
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

fn project(
    transaction: &rusqlite::Transaction<'_>,
    work: &Work,
    run_state: RunState,
    state: &str,
    detail: Option<&str>,
    result: Option<&NativeProcessingResult>,
) -> Result<SourceCapabilityRow, PostImportError> {
    let run = StructureRunRepo::new(transaction)
        .get(&work.owner.key)?
        .ok_or(PostImportError::Interrupted)?;
    if run.registration.owner != work.owner || run.state != run_state {
        return Err(PostImportError::Interrupted);
    }
    let rows = SourceCapabilityRepo::new(transaction);
    let revision = rows
        .get(&work.owner.key.case_id, &work.source, work.kind.wire())?
        .map_or(0, |row| row.revision)
        .checked_add(1)
        .ok_or(PostImportError::Interrupted)?;
    let mut row = SourceCapabilityRow {
        case_id: work.owner.key.case_id.clone(),
        data_source_id: work.source.clone(),
        capability: work.kind.wire().into(),
        state: state.into(),
        revision,
        progress_done: 0,
        progress_total: None,
        phase: Some(
            if matches!(run_state, RunState::Queued | RunState::Running) {
                state
            } else {
                "done"
            }
            .into(),
        ),
        detail: detail.map(str::to_owned),
        error_code: None,
        derived: 0,
        updated_at: chrono::Utc::now().to_rfc3339(),
    };
    if let Some(result) = result {
        row.progress_done = i64::try_from(result.counts.scanned_inputs)
            .map_err(|_| PostImportError::Interrupted)?;
        row.progress_total = Some(row.progress_done);
    }
    rows.upsert(&row)?;
    Ok(row)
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
                    != Some(&work.source)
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
