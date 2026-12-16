//! Typed classifications for Run-local result recovery; case-store errors remain fatal.
use domain::structure::{RunRecoveryCode as Code, RunRecoveryFailure, RunRecoveryStage};
use persistence_source::analysis_results::AnalysisResultError;
use persistence_sqlite::repositories::RunRepoError;

use super::StructureRunControlError;
use crate::{
    structure_import_service::{ManifestRecoveryFailure, StructureImportError},
    structure_run_service::StructureRunServiceError,
    structure_runtime::RuntimeError,
};

pub(super) fn manifest(failure: ManifestRecoveryFailure) -> RunRecoveryFailure {
    use ManifestRecoveryFailure as F;
    let code = match failure {
        F::MissingHandoff => Code::ManifestMissing,
        F::DestinationConflict => Code::ManifestConflict,
        F::WriteUnavailable => Code::ManifestWriteUnavailable,
        _ => Code::ManifestInvalid,
    };
    RunRecoveryFailure {
        stage: RunRecoveryStage::Preparation,
        code,
    }
}

pub(super) fn publication(error: &StructureRunControlError) -> Option<RunRecoveryFailure> {
    let code = match error {
        StructureRunControlError::Recovery(failure) => return Some(failure.clone()),
        StructureRunControlError::Import(error) => import(error),
        StructureRunControlError::Execution(error) => execution(error),
        _ => None,
    }?;
    Some(RunRecoveryFailure {
        stage: RunRecoveryStage::Publication,
        code,
    })
}

fn import(error: &StructureImportError) -> Option<Code> {
    match error {
        StructureImportError::InputSettings => Some(Code::ResultInvalid),
        StructureImportError::ResultRecovery(code) => Some(*code),
        StructureImportError::Submission(error) => execution(error),
        StructureImportError::RunStorage(error) => stored(error),
        StructureImportError::Catalog(error) => catalog(error),
        _ => None,
    }
}
fn stored(error: &RunRepoError) -> Option<Code> {
    match error {
        RunRepoError::Invalid(_) | RunRepoError::Conflict(_) => Some(Code::ResultInvalid),
        _ => None,
    }
}
fn execution(error: &StructureRunServiceError) -> Option<Code> {
    match error {
        StructureRunServiceError::InvalidRequest | StructureRunServiceError::Json(_) => {
            Some(Code::ResultInvalid)
        }
        StructureRunServiceError::Storage(error) => stored(error),
        StructureRunServiceError::Runtime(RuntimeError::AnalysisStorage(error)) => analysis(error),
        StructureRunServiceError::Runtime(RuntimeError::InvalidOutput) => Some(Code::ResultInvalid),
        StructureRunServiceError::Catalog(error) => catalog(error),
        _ => None,
    }
}
fn analysis(error: &AnalysisResultError) -> Option<Code> {
    use AnalysisResultError as E;
    match error {
        E::SourceChanged | E::GenerationMismatch | E::GenerationRetired | E::DependencyMismatch => {
            Some(Code::ResultGenerationChanged)
        }
        E::InvalidReceiptId
        | E::UnsafePath
        | E::SourceOwnerMismatch
        | E::OutputDigestMismatch
        | E::EnvelopeMismatch
        | E::ManifestMismatch
        | E::ContentConflict
        | E::Receipt(_)
        | E::Json(_) => Some(Code::ResultInvalid),
        // This branch only receives the read of a controlled per-source result path.
        E::Io(error) if error.kind() == std::io::ErrorKind::NotFound => Some(Code::ResultMissing),
        E::Storage(persistence_source::store::StorageError::EnvelopeDigestMismatch)
        | E::Storage(persistence_source::store::StorageError::InvalidEnvelope(_))
        | E::Storage(persistence_source::store::StorageError::Deserialization(_)) => {
            Some(Code::ResultInvalid)
        }
        _ => None,
    }
}
fn catalog(error: &import_core::catalog::NativeCatalogError) -> Option<Code> {
    use import_core::catalog::NativeCatalogError as E;
    match error {
        E::CatalogResultUnavailable | E::GenerationMissing => Some(Code::ResultMissing),
        E::CatalogResultChanged
        | E::InvalidNamespaceLocator
        | E::SourceOperationMismatch
        | E::PublicationPathMismatch => Some(Code::ResultInvalid),
        E::SourceChanged | E::SourceIdentity | E::AcquisitionIdentity => {
            Some(Code::ResultGenerationChanged)
        }
        _ => None,
    }
}

#[cfg(test)]
#[path = "../../tests/unit/structure_recovery_errors.rs"]
mod tests;
