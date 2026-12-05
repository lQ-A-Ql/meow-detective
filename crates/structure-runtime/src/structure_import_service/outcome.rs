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
    let prepared = crate::structure_run_control_service::publication::prepare(
        connection,
        case_root,
        owner,
        state,
        &submission,
    )
    .map_err(|error| match error {
        crate::structure_run_control_service::StructureRunControlError::Import(error) => *error,
        _ => StructureImportError::from(
            crate::structure_run_service::StructureRunServiceError::InvalidRequest,
        ),
    })?;
    if prepared.already_published {
        return Ok(());
    }
    publish_record(
        connection,
        case_root,
        owner,
        state,
        &record,
        &submission,
        &prepared.report,
        &prepared.summary_sha256,
    )
}

pub(crate) fn publish_validated_import_outcome(
    connection: &rusqlite::Connection,
    case_root: &Path,
    owner: &RunOwner,
    state: RunState,
    submission: &domain::structure::StructureSubmission,
    report: &outcome_counts::OutcomeReport,
    summary_sha256: &str,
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
        submission,
        report,
        summary_sha256,
    )
}

fn publish_record(
    connection: &rusqlite::Connection,
    _case_root: &Path,
    owner: &RunOwner,
    state: RunState,
    record: &RunRecord,
    submission: &StructureSubmission,
    report: &outcome_counts::OutcomeReport,
    summary_sha256: &str,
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
    publish_source_failures(&transaction, owner, &job, submission, report)?;
    publish_sets(&transaction, submission, report, state)?;
    jobs.publish_run_outcome(
        &job,
        job_state(state),
        job_detail(state),
        report.counts.warning_count,
        report.counts.skipped_count,
        report.counts.failed_count,
        partial,
    )?;
    crate::structure_run_control_service::publication::mark_published(
        &transaction,
        owner,
        summary_sha256,
    )
    .map_err(|error| match error {
        crate::structure_run_control_service::StructureRunControlError::Database(error) => {
            StructureImportError::Database(error)
        }
        _ => StructureImportError::InputSettings,
    })?;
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

fn job_detail(state: RunState) -> &'static str {
    match state {
        RunState::Succeeded | RunState::Partial => "Import completed",
        RunState::Cancelled => "Import cancelled",
        RunState::Interrupted => "Import interrupted",
        _ => "Import failed",
    }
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
