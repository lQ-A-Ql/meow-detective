use domain::structure::{CancellationScope, CapabilityKind, ConflictReason, EvidenceRequirement};

use super::super::{native_catalog::catalog_database_error, RuntimeError};

pub(super) fn missing(requirement: EvidenceRequirement) -> RuntimeError {
    RuntimeError::missing(requirement)
}

pub(super) fn changed() -> RuntimeError {
    RuntimeError::conflicted(ConflictReason::InputChanged)
}

pub(super) fn native(error: impl std::error::Error + Send + Sync + 'static) -> RuntimeError {
    RuntimeError::Io(std::io::Error::other(error))
}

pub(super) fn osdmap(
    error: ceph_reconstruction::ceph_reconstruction::OsdMapEvidenceError,
) -> RuntimeError {
    use ceph_reconstruction::ceph_reconstruction::OsdMapEvidenceError as Error;
    match error {
        Error::Cancelled => RuntimeError::cancelled(CancellationScope::Target),
        Error::ReplicaIdentityMismatch | Error::ReplicaNotInMap | Error::InconsistentMaps => {
            changed()
        }
        Error::PlacementNotProven | Error::PoolNotFound => {
            missing(EvidenceRequirement::NativeVersionWitness)
        }
        other => native(other),
    }
}

pub(super) fn cephfs(
    error: ceph_reconstruction::ceph_reconstruction::CephFsSourceError,
) -> RuntimeError {
    use ceph_reconstruction::ceph_reconstruction::CephFsSourceError;
    match error {
        CephFsSourceError::Cancelled => RuntimeError::cancelled(CancellationScope::Target),
        CephFsSourceError::StalePublication => changed(),
        CephFsSourceError::Database(error) => catalog_database_error(error),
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
        DerivedSourceError::Database(error) => catalog_database_error(error),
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
