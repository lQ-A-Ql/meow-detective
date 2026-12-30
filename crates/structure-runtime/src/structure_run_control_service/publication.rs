use std::path::Path;

use domain::structure::{RunOwner, RunState, StructureSubmission};
use persistence_sqlite::repositories::AttemptOutcome;
use persistence_sqlite::repositories::StructureLifecycleRepo;
use persistence_sqlite::{CaseWriteSession, CaseWriteTx};

use super::{Result, StructureRunControlError};
use crate::structure_import_service::{collect_outcome, OutcomeReport};

pub(crate) struct PreparedPublication {
    pub(crate) report: OutcomeReport,
    pub(crate) summary_blake3: String,
    pub(crate) already_published: bool,
}

pub(crate) fn prepare(
    connection: &mut CaseWriteSession,
    case_root: &Path,
    owner: &RunOwner,
    state: RunState,
    submission: &StructureSubmission,
) -> Result<PreparedPublication> {
    let repository = StructureLifecycleRepo::new(connection);
    if let Some(existing) = repository.get_outcome(owner)? {
        if existing.state != state {
            return Err(invalid_result());
        }
        let publication = repository.get_publication(owner)?;
        let already_published = publication
            .as_ref()
            .is_some_and(|value| value.status == "published");
        if let Some(publication) = publication {
            if publication.summary_blake3 != existing.summary_blake3 {
                return Err(invalid_result());
            }
            if publication.status == "failed" {
                repository.prepare_publication(owner, state, &existing.summary_blake3)?;
            }
        } else {
            repository.prepare_publication(owner, state, &existing.summary_blake3)?;
        }
        return Ok(PreparedPublication {
            report: deserialize_report(&existing)?,
            summary_blake3: existing.summary_blake3,
            already_published,
        });
    }

    let report = collect_outcome(connection, case_root, owner, submission)?;
    let summary_json =
        serde_json::to_string(&report).map_err(|_| StructureRunControlError::InvalidRequest)?;
    let summary_blake3 = blake3::hash(summary_json.as_bytes()).to_hex().to_string();
    connection.with_immediate_tx(|transaction| -> Result<()> {
        let repository = StructureLifecycleRepo::new(transaction);
        if repository.get_outcome(owner)?.is_none() {
            repository.insert_outcome(
                owner,
                state,
                "run-outcome-blake3-v2",
                &summary_json,
                &summary_blake3,
            )?;
        }
        repository.prepare_publication(owner, state, &summary_blake3)?;
        Ok(())
    })?;
    Ok(PreparedPublication {
        report,
        summary_blake3,
        already_published: false,
    })
}

pub(crate) fn mark_published(
    transaction: &CaseWriteTx<'_>,
    owner: &RunOwner,
    summary_blake3: &str,
) -> Result<()> {
    StructureLifecycleRepo::new(transaction).mark_published(owner, summary_blake3)?;
    let repository = persistence_sqlite::repositories::StructureRunRepo::new(transaction);
    let state = repository
        .get(&owner.key)?
        .ok_or(StructureRunControlError::Unavailable)?
        .state;
    repository.clear_recovery_failure_in_transaction(owner, state)?;
    Ok(())
}

fn deserialize_report(outcome: &AttemptOutcome) -> Result<OutcomeReport> {
    if outcome.summary_schema != "run-outcome-blake3-v2"
        || blake3::hash(outcome.summary_json.as_bytes())
            .to_hex()
            .as_str()
            != outcome.summary_blake3
    {
        return Err(invalid_result());
    }
    serde_json::from_str(&outcome.summary_json).map_err(|_| invalid_result())
}

fn invalid_result() -> StructureRunControlError {
    StructureRunControlError::Recovery(domain::structure::RunRecoveryFailure {
        stage: domain::structure::RunRecoveryStage::Publication,
        code: domain::structure::RunRecoveryCode::ResultInvalid,
    })
}
