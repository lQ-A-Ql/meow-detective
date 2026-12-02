use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::structure_runtime::RuntimeReport;
use domain::structure::{ActivityState, RunOwner, TargetStatus};
use evidence_access::structure_access::acquire_registered_scope;
use persistence_sqlite::repositories::structure_receipt_repo::{
    StoredStructureReceipt, StructureReceiptRepo,
};
use source_kernel::source_runtime::read_scope::SourceReadScope;

use super::StructureRunServiceError;

pub(super) fn acquire(
    connection: &rusqlite::Connection,
    root: &Path,
    owner: &RunOwner,
    report: &RuntimeReport,
) -> Result<Vec<SourceReadScope>, StructureRunServiceError> {
    validate_epochs(report)?;
    let mut receipts = BTreeSet::new();
    let mut physical = BTreeSet::new();
    for activity in &report.activities {
        if activity.state != ActivityState::Succeeded
            || report
                .unavailable_activities
                .contains_key(&activity.work_key)
        {
            continue;
        }
        let id = activity
            .output_receipt
            .as_ref()
            .ok_or(StructureRunServiceError::InvalidRequest)?;
        receipts.insert(id.clone());
        if report
            .native_results
            .get(&activity.work_key)
            .is_some_and(|result| result.requires_registered_scope())
        {
            physical.insert(id.clone());
        }
    }
    for target in &report.target_results {
        if matches!(
            target.status,
            TargetStatus::Verified | TargetStatus::Partial
        ) {
            receipts.extend(target.evidence_ids.iter().cloned());
        }
    }
    let repository = StructureReceiptRepo::new(connection);
    let mut scopes = BTreeMap::new();
    for id in receipts {
        let receipt = repository
            .get_for_run(owner, &id)?
            .ok_or(StructureRunServiceError::InvalidRequest)?;
        let (scope, fingerprint, generation) = match &receipt {
            StoredStructureReceipt::Range(value) => (
                acquire_registered_scope(connection, root, &value.source_revision)?,
                &value.scope_fingerprint,
                &value.generation_identity,
            ),
            StoredStructureReceipt::Snapshot(value) => {
                let scope = if physical.contains(&id) {
                    acquire_registered_scope(connection, root, &value.source_revision)?
                } else {
                    SourceReadScope::acquire(root, &value.source_revision)?
                };
                (scope, &value.scope_fingerprint, &value.generation_identity)
            }
        };
        if scope.fingerprint() != fingerprint || scope.generation_identity() != generation {
            return Err(StructureRunServiceError::InvalidRequest);
        }
        scopes.insert(scope.fingerprint().to_owned(), scope);
    }
    Ok(scopes.into_values().collect())
}

pub(super) fn validate_epochs(report: &RuntimeReport) -> Result<(), StructureRunServiceError> {
    for (key, witnesses) in &report.revocation_witnesses {
        if !report.unavailable_activities.contains_key(key) {
            for witness in witnesses {
                witness.validate()?;
            }
        }
    }
    Ok(())
}
