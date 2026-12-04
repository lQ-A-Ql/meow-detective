use std::path::Path;

use domain::structure::{RunOwner, RunState, StructureSubmission};
use persistence_sqlite::repositories::structure_lifecycle_repo::{
    AttemptOutcome, StructureLifecycleRepo,
};
use rusqlite::{Connection, Transaction, TransactionBehavior};
use sha2::{Digest, Sha256};

use super::{Result, StructureRunControlError};
use crate::structure_import_service::{collect_outcome, OutcomeReport};

pub(crate) struct PreparedPublication {
    pub(crate) report: OutcomeReport,
    pub(crate) summary_sha256: String,
    pub(crate) already_published: bool,
}

pub(crate) fn prepare(
    connection: &Connection,
    case_root: &Path,
    owner: &RunOwner,
    state: RunState,
    submission: &StructureSubmission,
) -> Result<PreparedPublication> {
    let repository = StructureLifecycleRepo::new(connection);
    if let Some(existing) = repository.get_outcome(owner)? {
        if existing.state != state {
            return Err(StructureRunControlError::InvalidRequest);
        }
        let publication = repository.get_publication(owner)?;
        let already_published = publication
            .as_ref()
            .is_some_and(|value| value.status == "published");
        if let Some(publication) = publication {
            if publication.summary_sha256 != existing.summary_sha256 {
                return Err(StructureRunControlError::InvalidRequest);
            }
        } else {
            repository.prepare_publication(owner, state, &existing.summary_sha256)?;
        }
        return Ok(PreparedPublication {
            report: deserialize_report(&existing)?,
            summary_sha256: existing.summary_sha256,
            already_published,
        });
    }

    let report = collect_outcome(connection, case_root, owner, submission)?;
    let summary_json =
        serde_json::to_string(&report).map_err(|_| StructureRunControlError::InvalidRequest)?;
    let summary_sha256 = hex::encode(Sha256::digest(summary_json.as_bytes()));
    let transaction = Transaction::new_unchecked(connection, TransactionBehavior::Immediate)
        .map_err(persistence_sqlite::DbError::from)?;
    let repository = StructureLifecycleRepo::new(&transaction);
    if repository.get_outcome(owner)?.is_none() {
        repository.insert_outcome(
            owner,
            state,
            "run-outcome-v1",
            &summary_json,
            &summary_sha256,
        )?;
    }
    repository.prepare_publication(owner, state, &summary_sha256)?;
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    Ok(PreparedPublication {
        report,
        summary_sha256,
        already_published: false,
    })
}

pub(crate) fn prepare_terminal(
    connection: &Connection,
    owner: &RunOwner,
    state: RunState,
    submission: &StructureSubmission,
) -> Result<PreparedPublication> {
    let repository = StructureLifecycleRepo::new(connection);
    if let Some(existing) = repository.get_outcome(owner)? {
        if existing.state != state {
            return Err(StructureRunControlError::InvalidRequest);
        }
        let publication = repository.get_publication(owner)?;
        let already_published = publication
            .as_ref()
            .is_some_and(|value| value.status == "published");
        if let Some(publication) = publication {
            if publication.summary_sha256 != existing.summary_sha256 {
                return Err(StructureRunControlError::InvalidRequest);
            }
        } else {
            repository.prepare_publication(owner, state, &existing.summary_sha256)?;
        }
        return Ok(PreparedPublication {
            report: deserialize_report(&existing)?,
            summary_sha256: existing.summary_sha256,
            already_published,
        });
    }

    let report = OutcomeReport::terminal(submission);
    let summary_json =
        serde_json::to_string(&report).map_err(|_| StructureRunControlError::InvalidRequest)?;
    let summary_sha256 = hex::encode(Sha256::digest(summary_json.as_bytes()));
    let transaction = Transaction::new_unchecked(connection, TransactionBehavior::Immediate)
        .map_err(persistence_sqlite::DbError::from)?;
    let repository = StructureLifecycleRepo::new(&transaction);
    if repository.get_outcome(owner)?.is_none() {
        repository.insert_outcome(
            owner,
            state,
            "run-outcome-v1",
            &summary_json,
            &summary_sha256,
        )?;
    }
    repository.prepare_publication(owner, state, &summary_sha256)?;
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    Ok(PreparedPublication {
        report,
        summary_sha256,
        already_published: false,
    })
}

pub(crate) fn mark_published(
    transaction: &Transaction<'_>,
    owner: &RunOwner,
    summary_sha256: &str,
) -> Result<()> {
    StructureLifecycleRepo::new(transaction)
        .mark_published(owner, summary_sha256)
        .map_err(Into::into)
}

fn deserialize_report(outcome: &AttemptOutcome) -> Result<OutcomeReport> {
    if outcome.summary_schema != "run-outcome-v1" {
        return Err(StructureRunControlError::InvalidRequest);
    }
    serde_json::from_str(&outcome.summary_json)
        .map_err(|_| StructureRunControlError::InvalidRequest)
}
