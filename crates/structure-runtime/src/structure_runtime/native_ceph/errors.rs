use domain::structure::{CancellationScope, CapabilityKind, ConflictReason, EvidenceRequirement};

use super::super::RuntimeError;

pub(super) fn missing(requirement: EvidenceRequirement) -> RuntimeError {
    RuntimeError::missing(requirement)
}

pub(super) fn changed() -> RuntimeError {
    RuntimeError::conflicted(ConflictReason::InputChanged)
}

pub(super) fn native(error: impl std::error::Error + Send + Sync + 'static) -> RuntimeError {
    RuntimeError::Io(std::io::Error::other(error))
}

pub(super) fn database(error: persistence_sqlite::DbError) -> RuntimeError {
    super::super::native_catalog::catalog_database_error(error)
}

pub(super) fn cephfs(
    error: ceph_reconstruction::ceph_reconstruction::CephFsSourceError,
) -> RuntimeError {
    use ceph_reconstruction::ceph_reconstruction::CephFsSourceError;
    match error {
        CephFsSourceError::Cancelled => RuntimeError::cancelled(CancellationScope::Target),
        CephFsSourceError::StalePublication => changed(),
        CephFsSourceError::Database(error) => database(error),
        CephFsSourceError::Io(error) => super::super::proof_state::classify(error),
        CephFsSourceError::PresenceNotProven(_) => {
            missing(EvidenceRequirement::NativeVersionWitness)
        }
        CephFsSourceError::IncompleteNamespace | CephFsSourceError::RetainedIncompleteSource => {
            missing(EvidenceRequirement::NamespacePage)
        }
        error => native(error),
    }
}

pub(super) fn derived(
    error: source_reconstruction::derived_source_service::DerivedSourceError,
) -> RuntimeError {
    use source_reconstruction::derived_source_service::DerivedSourceError;
    match error {
        DerivedSourceError::ProcessingCancelled => {
            RuntimeError::cancelled(CancellationScope::Target)
        }
        DerivedSourceError::Database(error) => database(error),
        DerivedSourceError::Io(error) => super::super::proof_state::classify(error),
        DerivedSourceError::IncompleteScope
        | DerivedSourceError::MissingInventory { .. }
        | DerivedSourceError::ReplicaCoverageNotProven { .. } => {
            missing(EvidenceRequirement::ReferencedContent)
        }
        DerivedSourceError::ConflictingInventory { .. } => changed(),
        DerivedSourceError::UnsupportedLvm(_) | DerivedSourceError::NoFilesystem(_) => {
            RuntimeError::unsupported(CapabilityKind::Namespace)
        }
        error => native(error),
    }
}
