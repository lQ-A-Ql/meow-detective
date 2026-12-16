use std::path::Path;

use domain::structure::{RunRecoveryCode, RunRecoveryFailure, RunRecoveryStage, RunState};
use persistence_sqlite::{
    repositories::{RunCreation, StructureRunRepo},
    CaseWriteSession,
};

use super::{recovery::ManifestRecoveryFailure, StructureImportError, StructureImportResult};

/// Admission is already committed; only preparation of its original identity remains.
pub fn prepare_accepted_import(
    connection: &mut CaseWriteSession,
    root: &Path,
    creation: RunCreation,
) -> StructureImportResult {
    let owner = &creation.run.registration.owner;
    connection.with_immediate_tx(|transaction| {
        let current = crate::run_recovery::require_owner(transaction, owner)?;
        if current.state != RunState::Queued {
            return Ok(RunCreation {
                created: creation.created,
                run: current,
            });
        }
        match super::recovery::recover_run_manifest(transaction, root, &owner.key) {
            Ok(_) => Ok(RunCreation {
                created: creation.created,
                run: current,
            }),
            Err(StructureImportError::Manifest(error)) => {
                crate::run_recovery::record_in_transaction(
                    transaction,
                    owner,
                    &manifest_failure(error),
                )
                .map_err(|error| match error {
                    crate::run_recovery::RecoveryRecordError::Run(error) => {
                        StructureImportError::RunStorage(error)
                    }
                    crate::run_recovery::RecoveryRecordError::JobBinding => {
                        StructureImportError::RunStorage(
                            persistence_sqlite::repositories::RunRepoError::Invalid(
                                "run has no owned original job",
                            ),
                        )
                    }
                })?;
                let run = StructureRunRepo::new(transaction)
                    .get(&owner.key)?
                    .ok_or(persistence_sqlite::repositories::RunRepoError::NotFound)?;
                Ok(RunCreation {
                    created: creation.created,
                    run,
                })
            }
            Err(error) => Err(error),
        }
    })
}

pub(crate) fn manifest_failure(failure: ManifestRecoveryFailure) -> RunRecoveryFailure {
    use ManifestRecoveryFailure as F;
    RunRecoveryFailure {
        stage: RunRecoveryStage::Preparation,
        code: match failure {
            F::MissingHandoff => RunRecoveryCode::ManifestMissing,
            F::DestinationConflict => RunRecoveryCode::ManifestConflict,
            F::WriteUnavailable => RunRecoveryCode::ManifestWriteUnavailable,
            _ => RunRecoveryCode::ManifestInvalid,
        },
    }
}
