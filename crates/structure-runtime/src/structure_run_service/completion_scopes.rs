use crate::structure_runtime::RuntimeReport;
use domain::structure::{ActivityState, RunOwner, StructureSubmission, TargetStatus};
use persistence_sqlite::repositories::{RunPageRequest, RunRepoError, StructureRunRepo};
use source_kernel::source_runtime::SourcePublicationGuard;

use super::StructureRunServiceError;

pub(super) fn selected(report: &RuntimeReport) -> Vec<SourcePublicationGuard> {
    report.publication_guards.values().cloned().collect()
}

/// This path records terminal accounting only; it never publishes available content.
pub(super) fn require_failure_only(
    connection: &persistence_sqlite::CaseWriteTx<'_>,
    owner: &RunOwner,
    submission: &StructureSubmission,
    report: &RuntimeReport,
) -> Result<(), StructureRunServiceError> {
    let repository = StructureRunRepo::new(connection);
    if !repository.owner_is_running(owner)? {
        return Err(RunRepoError::LostOwner.into());
    }
    let run = repository.get(&owner.key)?.ok_or(RunRepoError::NotFound)?;
    if report.run_id != owner.activity_run_id()?
        || submission.fingerprint()? != run.registration.request.request_sha256
    {
        return Err(StructureRunServiceError::InvalidRequest);
    }
    for result in &report.target_results {
        result
            .validate()
            .map_err(|_| StructureRunServiceError::InvalidRequest)?;
        if matches!(
            result.status,
            TargetStatus::Verified | TargetStatus::Partial
        ) || !result.evidence_ids.is_empty()
            || result
                .coverage
                .has_proven_portion()
                .map_err(|_| StructureRunServiceError::InvalidRequest)?
        {
            return Err(StructureRunServiceError::InvalidRequest);
        }
    }
    for result in &report.goal_results {
        result
            .validate()
            .map_err(|_| StructureRunServiceError::InvalidRequest)?;
        if matches!(
            result.status,
            TargetStatus::Verified | TargetStatus::Partial
        ) || !result.evidence_ids.is_empty()
        {
            return Err(StructureRunServiceError::InvalidRequest);
        }
    }
    if report
        .analysis_results
        .keys()
        .chain(report.native_results.keys())
        .chain(report.read_plans.keys())
        .any(|key| !report.unavailable_activities.contains_key(key))
    {
        return Err(StructureRunServiceError::InvalidRequest);
    }
    // The resident report omits retired activities. Check their persisted terminal state too.
    let mut cursor = None;
    loop {
        let page = repository.list_activities(
            &owner.key,
            &owner.attempt_id,
            RunPageRequest {
                limit: submission.resource_policy.page_rows.min(512) as u16,
                max_bytes: submission.resource_policy.page_bytes.min(4 * 1024 * 1024) as u32,
                cursor,
            },
        )?;
        for entry in page.entries {
            let activity = entry.registration.activity;
            if activity.attempt_id != owner.attempt_id || activity.owner_id != owner.owner_id {
                return Err(RunRepoError::LostOwner.into());
            }
            let bootstrap = entry
                .registration
                .definition
                .get("kind")
                .and_then(serde_json::Value::as_str)
                == Some("source_bootstrap");
            if !activity.state.is_terminal()
                || activity.state == ActivityState::Succeeded
                    && !bootstrap
                    && !report
                        .unavailable_activities
                        .contains_key(&activity.work_key)
            {
                return Err(StructureRunServiceError::InvalidRequest);
            }
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            return Ok(());
        }
    }
}
