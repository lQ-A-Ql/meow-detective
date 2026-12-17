use domain::structure::{RunOwner, RunState};
use import_core::pipeline::ApplicationEvent;
use persistence_sqlite::repositories::SourceCapabilityRepo;
use persistence_sqlite::repositories::SourceCapabilityRow;
use persistence_sqlite::repositories::StructureRunRepo;

use super::{lifecycle::Work, PostImportError, PostImportRuntime};

pub(super) fn active(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    work: &Work,
) -> Result<(), PostImportError> {
    let run = StructureRunRepo::new(connection)
        .get(&work.owner.key)?
        .ok_or(PostImportError::Interrupted)?;
    if run.registration.owner != work.owner
        || !matches!(run.state, RunState::Queued | RunState::Running)
    {
        return Ok(());
    }
    let revision = SourceCapabilityRepo::new(connection)
        .get(&work.owner.key.case_id, &work.source, work.kind.wire())?
        .map_or(0, |row| row.revision);
    import_core::pipeline::publish_application_event(
        work.runtime.events.as_deref(),
        ApplicationEvent::CapabilityStatusChanged {
            case_id: work.owner.key.case_id.clone(),
            data_source_id: work.source.clone(),
            capability: domain::capability::CapabilityKind::from_storage_str(work.kind.wire())
                .map_err(std::io::Error::other)?,
            state: if run.state == RunState::Queued {
                domain::capability::CapabilityState::Queued
            } else {
                domain::capability::CapabilityState::Running
            },
            revision: u64::try_from(revision).map_err(std::io::Error::other)?,
            attempt_id: work.owner.attempt_id.clone(),
        },
    )?;
    Ok(())
}

pub(super) fn persist_terminal(
    conn: &mut persistence_sqlite::CaseWriteSession,
    work: &Work,
    state: RunState,
) -> Result<(), PostImportError> {
    match state {
        RunState::Succeeded | RunState::Partial => Ok(()),
        RunState::Cancelled | RunState::Failed | RunState::Interrupted => {
            terminal(conn, work, state)
        }
        _ => Err(PostImportError::Interrupted),
    }
}

pub(super) fn notify_terminal(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    work: &Work,
    state: RunState,
) -> Result<(), PostImportError> {
    let row = match state {
        RunState::Succeeded | RunState::Partial => published(conn, work)?,
        RunState::Cancelled | RunState::Failed | RunState::Interrupted => {
            let run = StructureRunRepo::new(conn)
                .get(&work.owner.key)?
                .ok_or(PostImportError::Interrupted)?;
            if run.registration.owner != work.owner || run.state != state {
                return Err(PostImportError::Interrupted);
            }
            SourceCapabilityRepo::new(conn)
                .get(&work.owner.key.case_id, &work.source, work.kind.wire())?
                .ok_or(PostImportError::Interrupted)?
        }
        _ => return Err(PostImportError::Interrupted),
    };
    status(&work.runtime, &row, &work.owner.attempt_id)?;
    if row.capability == "timeline" && row.state == "ready" {
        import_core::pipeline::publish_application_event(
            work.runtime.events.as_deref(),
            ApplicationEvent::TimelineUpdated {
                case_id: row.case_id.clone(),
                data_source_id: row.data_source_id.clone(),
            },
        )?;
    }
    Ok(())
}

fn published(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    work: &Work,
) -> Result<SourceCapabilityRow, PostImportError> {
    let row = SourceCapabilityRepo::new(connection)
        .get(&work.owner.key.case_id, &work.source, work.kind.wire())?
        .ok_or(PostImportError::Interrupted)?;
    if row.result_attempt_id.as_deref() != Some(work.owner.attempt_id.as_str())
        || row.result_owner_id.as_deref() != Some(work.owner.owner_id.as_str())
    {
        return Err(PostImportError::Interrupted);
    }
    Ok(row)
}

fn terminal(
    connection: &mut persistence_sqlite::CaseWriteSession,
    work: &Work,
    state: RunState,
) -> Result<(), PostImportError> {
    connection.with_immediate_tx(|transaction| {
        let run = StructureRunRepo::new(transaction)
            .get(&work.owner.key)?
            .ok_or(PostImportError::Interrupted)?;
        if run.registration.owner != work.owner || run.state != state {
            return Err(PostImportError::Interrupted);
        }
        let rows = SourceCapabilityRepo::new(transaction);
        if let Some(existing) = rows.get(&work.owner.key.case_id, &work.source, work.kind.wire())? {
            if matches!(existing.state.as_str(), "ready" | "partial") {
                return Ok(());
            }
        }
        let mut row = rows
            .get(&work.owner.key.case_id, &work.source, work.kind.wire())?
            .unwrap_or_else(|| empty_row(&work.owner, work));
        row.state = if state == RunState::Cancelled {
            "cancelled"
        } else {
            "failed"
        }
        .into();
        row.phase = Some("done".into());
        row.detail = Some(detail(state).into());
        row.error_code = None;
        row.updated_at = chrono::Utc::now().to_rfc3339();
        rows.upsert(&row)?;
        Ok(())
    })
}

fn empty_row(owner: &RunOwner, work: &Work) -> SourceCapabilityRow {
    SourceCapabilityRow {
        case_id: owner.key.case_id.clone(),
        data_source_id: work.source.clone(),
        capability: work.kind.wire().into(),
        state: "failed".into(),
        revision: 0,
        progress_done: 0,
        progress_total: None,
        phase: None,
        detail: None,
        error_code: None,
        derived: 0,
        result_source_revision: None,
        result_attempt_id: None,
        result_owner_id: None,
        result_receipt_id: None,
        result_sha256: None,
        result_generation_name: None,
        updated_at: chrono::Utc::now().to_rfc3339(),
    }
}

fn detail(state: RunState) -> &'static str {
    match state {
        RunState::Cancelled => "Source processing cancelled",
        RunState::Interrupted => "Source processing was interrupted",
        _ => "Source processing failed",
    }
}

pub(super) fn status(
    runtime: &PostImportRuntime,
    row: &SourceCapabilityRow,
    attempt_id: &str,
) -> Result<(), PostImportError> {
    import_core::pipeline::publish_application_event(
        runtime.events.as_deref(),
        ApplicationEvent::CapabilityStatusChanged {
            case_id: row.case_id.clone(),
            data_source_id: row.data_source_id.clone(),
            capability: domain::capability::CapabilityKind::from_storage_str(&row.capability)
                .map_err(std::io::Error::other)?,
            state: domain::capability::CapabilityState::from_storage_str(&row.state)
                .map_err(std::io::Error::other)?,
            revision: u64::try_from(row.revision).map_err(std::io::Error::other)?,
            attempt_id: attempt_id.into(),
        },
    )?;
    Ok(())
}
