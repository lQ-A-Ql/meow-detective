use std::{collections::BTreeSet, path::Path};

use domain::structure::{RunOwner, RunState, StructureInputRef, StructureSubmission};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo,
    job_repo::JobRepo,
    linux_import_set_repo::LinuxImportSetRepo,
    structure_run_repo::{RunRecord, StructureRunRepo},
};

use super::{outcome_counts, StructureImportError};

pub fn publish_import_outcome(
    connection: &rusqlite::Connection,
    case_root: &Path,
    owner: &RunOwner,
    state: RunState,
) -> Result<(), StructureImportError> {
    let record = StructureRunRepo::new(connection)
        .get(&owner.key)?
        .ok_or(StructureImportError::InputSettings)?;
    let submission: StructureSubmission =
        serde_json::from_value(record.registration.request.payload.clone())
            .map_err(crate::structure_run_service::StructureRunServiceError::from)?;
    submission.validate()?;
    publish_record(connection, case_root, owner, state, &record, &submission)
}

pub(crate) fn publish_validated_import_outcome(
    connection: &rusqlite::Connection,
    case_root: &Path,
    owner: &RunOwner,
    state: RunState,
    run: &crate::structure_run_service::ValidatedRun,
) -> Result<(), StructureImportError> {
    let record = StructureRunRepo::new(connection)
        .get(&owner.key)?
        .ok_or(StructureImportError::InputSettings)?;
    publish_record(
        connection,
        case_root,
        owner,
        state,
        &record,
        &run.submission,
    )
}

fn publish_record(
    connection: &rusqlite::Connection,
    case_root: &Path,
    owner: &RunOwner,
    state: RunState,
    record: &RunRecord,
    submission: &StructureSubmission,
) -> Result<(), StructureImportError> {
    if record.registration.owner != *owner
        || record.state != state
        || !(state.is_terminal() || state == RunState::Interrupted)
    {
        return Err(StructureImportError::InputSettings);
    }
    let job = domain::JobId(
        record
            .registration
            .job_id
            .clone()
            .ok_or(StructureImportError::InputSettings)?,
    );
    let report = outcome_counts::collect(connection, case_root, owner, submission)?;
    let transaction =
        rusqlite::Transaction::new_unchecked(connection, rusqlite::TransactionBehavior::Immediate)
            .map_err(persistence_sqlite::DbError::from)?;
    let current = StructureRunRepo::new(&transaction)
        .get(&owner.key)?
        .ok_or(StructureImportError::InputSettings)?;
    if current.registration.owner != *owner
        || current.state != state
        || current.event_sequence != record.event_sequence
    {
        return Err(StructureImportError::InputSettings);
    }
    let jobs = JobRepo::new(&transaction);
    let partial = state == RunState::Partial;
    let saved = jobs
        .find_by_id(&job)?
        .ok_or(StructureImportError::InputSettings)?;
    if !matches!(saved.status.as_str(), "pending" | "running" | "cancelling") {
        if saved.status != job_state(state)
            || saved.warning_count != report.counts.warning_count
            || saved.skipped_count != report.counts.skipped_count
            || saved.failed_count != report.counts.failed_count
            || saved.partial != partial
        {
            return Err(StructureImportError::InputSettings);
        }
        return Ok(());
    }
    publish_source_failures(&transaction, owner, &job, submission, &report)?;
    publish_sets(&transaction, submission, &report, state)?;
    jobs.update_outcome_counts(
        &job,
        report.counts.warning_count,
        report.counts.skipped_count,
        report.counts.failed_count,
        partial,
    )?;
    finish_job(&jobs, &job, state)?;
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    Ok(())
}

fn publish_source_failures(
    transaction: &rusqlite::Transaction<'_>,
    owner: &RunOwner,
    job: &domain::JobId,
    submission: &StructureSubmission,
    report: &outcome_counts::OutcomeReport,
) -> Result<(), StructureImportError> {
    let case = domain::CaseId(owner.key.case_id.clone());
    for input in submission
        .inputs
        .iter()
        .filter(|input| report.sources.contains_key(input.source_id()))
    {
        let source = &report.sources[input.source_id()];
        if source.published.is_some() {
            continue;
        }
        if let Some(failure) = &source.failure {
            let input = match &source.capture {
                Some(capture) => StructureInputRef::Registered {
                    capture: capture.clone(),
                },
                None => input.clone(),
            };
            import_core::native_catalog_service::record_catalog_failure_in_transaction(
                transaction,
                &case,
                &input,
                job,
                failure,
            )?;
        }
    }
    Ok(())
}

fn finish_job(
    jobs: &JobRepo<'_>,
    job: &domain::JobId,
    state: RunState,
) -> Result<(), StructureImportError> {
    match state {
        RunState::Succeeded | RunState::Partial => {
            jobs.complete_committed(job, "Import completed")?
        }
        RunState::Cancelled => {
            jobs.cancel(job, "Import cancelled")?;
        }
        RunState::Failed => jobs.fail_interrupted(job, "Import failed")?,
        RunState::Interrupted => jobs.fail_interrupted(job, "Import interrupted")?,
        _ => return Err(StructureImportError::InputSettings),
    }
    Ok(())
}

fn publish_sets(
    connection: &rusqlite::Connection,
    submission: &StructureSubmission,
    report: &outcome_counts::OutcomeReport,
    state: RunState,
) -> Result<(), StructureImportError> {
    let Some(options) = &submission.import_options else {
        return Ok(());
    };
    let sources = DataSourceRepo::new(connection);
    let sets = LinuxImportSetRepo::new(connection);
    let set_state = match state {
        RunState::Succeeded => "ready",
        RunState::Partial => "partial",
        RunState::Failed => "failed",
        RunState::Cancelled => "cancelled",
        RunState::Interrupted => "interrupted",
        _ => return Err(StructureImportError::InputSettings),
    };
    let mut touched = BTreeSet::new();
    for source in options
        .sources
        .iter()
        .filter(|source| report.sources.contains_key(&source.source_id))
    {
        let storage = sources.find_storage(&domain::DataSourceId(source.source_id.clone()))?;
        let outcome = report
            .sources
            .get(&source.source_id)
            .ok_or(StructureImportError::InputSettings)?;
        if let Some(member) = &source.import_set {
            if touched.insert(member.id.clone()) {
                let (case, count): (String, u32) = connection
                    .query_row(
                        "SELECT case_id,member_count FROM linux_import_sets WHERE id=?1",
                        [&member.id],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .map_err(persistence_sqlite::DbError::from)?;
                if case != submission.case_id || count != member.count {
                    return Err(StructureImportError::InputSettings);
                }
            }
            let (member_state, error) = member_outcome(outcome, state)?;
            let error = storage
                .as_ref()
                .filter(|storage| storage.import_state == member_state)
                .and_then(|storage| storage.last_error.clone())
                .or(error);
            if storage.is_some() {
                if sources
                    .case_id(&domain::DataSourceId(source.source_id.clone()))?
                    .0
                    != submission.case_id
                {
                    return Err(StructureImportError::InputSettings);
                }
                if sets
                    .find_member_source_id(&submission.case_id, &member.id, member.index)?
                    .is_some_and(|bound| bound != source.source_id)
                {
                    return Err(StructureImportError::InputSettings);
                }
                sets.bind_member_source(&member.id, member.index, &source.source_id)?;
            }
            sets.update_member_state(&member.id, member.index, member_state, error.as_deref())?;
        }
    }
    for set in touched {
        let members = sets.find_members(&set)?;
        let ready = members
            .iter()
            .filter(|member| matches!(member.import_state.as_str(), "ready" | "ready_metadata"))
            .count() as u32;
        let failed = members
            .iter()
            .filter(|member| member.import_state == "failed")
            .count() as u32;
        let error = members
            .iter()
            .find_map(|member| member.last_error.as_deref());
        let set_state = if state == RunState::Succeeded && ready as usize != members.len() {
            "partial"
        } else {
            set_state
        };
        sets.update_state(&set, set_state, ready, failed, error)?;
    }
    Ok(())
}

fn job_state(state: RunState) -> &'static str {
    match state {
        RunState::Succeeded | RunState::Partial => "completed",
        RunState::Cancelled => "cancelled",
        _ => "failed",
    }
}

fn member_outcome(
    source: &outcome_counts::SourceOutcome,
    state: RunState,
) -> Result<(&'static str, Option<String>), StructureImportError> {
    let failure = source
        .catalog_unavailability
        .as_ref()
        .or(source.failure.as_ref());
    let error = failure
        .map(serde_json::to_string)
        .transpose()
        .map_err(crate::structure_run_service::StructureRunServiceError::from)?;
    if let Some(catalog) = source
        .published
        .as_ref()
        .filter(|_| source.catalog_unavailability.is_none())
    {
        return Ok((
            match catalog.content {
                import_core::native_catalog_service::CatalogContent::Filesystem => "ready",
                _ => "ready_metadata",
            },
            error,
        ));
    }
    if failure.is_some_and(|failure| {
        matches!(failure, domain::structure::TargetFailure::Cancelled { .. })
    }) {
        return Ok(("cancelled", error));
    }
    if error.is_some() {
        return Ok(("failed", error));
    }
    let detail = serde_json::json!({"runState":state,"catalogPublished":false}).to_string();
    Ok((
        if state == RunState::Cancelled {
            "cancelled"
        } else {
            "failed"
        },
        Some(detail),
    ))
}
