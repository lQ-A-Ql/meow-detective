use evidence_access::storage_pools as pools;
use evidence_access::structure_access as inspection;
use std::collections::{BTreeMap, BTreeSet};

use domain::structure::{ConflictReason, SourceCaptureRef, SourceRevisionContent};
use persistence_sqlite::repositories::SourceRevisionRepo;

use super::{super::RuntimeError, NativeInputBinding};

pub(super) fn current_capture(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    capture: &SourceCaptureRef,
) -> Result<SourceRevisionContent, RuntimeError> {
    capture
        .validate()
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    let content = SourceRevisionRepo::new(connection)
        .current_content(&capture.source)
        .map_err(super::super::native_catalog::catalog_database_error)?;
    if content.acquisition_id != capture.acquisition_id {
        return Err(conflict());
    }
    Ok(content)
}

pub(in crate::structure_runtime) struct NativeBindingIndex<'a>(
    BTreeMap<&'a str, &'a NativeInputBinding>,
);

impl<'a> NativeBindingIndex<'a> {
    pub(in crate::structure_runtime) fn new(
        inputs: &'a [NativeInputBinding],
        input_ids: &BTreeSet<String>,
    ) -> Result<Self, RuntimeError> {
        if inputs.is_empty() {
            return Err(RuntimeError::InvalidOutput);
        }
        let mut by_id = BTreeMap::new();
        for input in inputs {
            input
                .capture
                .validate()
                .map_err(|_| RuntimeError::InvalidOutput)?;
            input
                .capability
                .validate()
                .map_err(|_| RuntimeError::InvalidOutput)?;
            let id = input.capability.id.as_str();
            if !input_ids.contains(id)
                || input.capability.revision != input.capture.source.revision
                || by_id.insert(id, input).is_some()
            {
                return Err(RuntimeError::InvalidOutput);
            }
        }
        Ok(Self(by_id))
    }

    pub(in crate::structure_runtime) fn contains(&self, input: &NativeInputBinding) -> bool {
        self.0.get(input.capability.id.as_str()).copied() == Some(input)
    }
}

pub(super) fn bindings<'a>(
    bindings: &'a [NativeInputBinding],
    input_ids: &BTreeSet<String>,
) -> Result<NativeBindingIndex<'a>, RuntimeError> {
    let index = NativeBindingIndex::new(bindings, input_ids)?;
    let mut sources = BTreeSet::new();
    for binding in bindings {
        if !sources.insert(&binding.capture.source) {
            return Err(RuntimeError::InvalidOutput);
        }
    }
    Ok(index)
}

pub(super) fn conflict() -> RuntimeError {
    RuntimeError::conflicted(ConflictReason::InputChanged)
}

pub(super) fn native_error(error: impl std::error::Error + Send + Sync + 'static) -> RuntimeError {
    RuntimeError::Io(std::io::Error::other(error))
}

pub(super) fn access_error(error: inspection::TargetAccessError) -> RuntimeError {
    match error {
        inspection::TargetAccessError::Io(error) => super::super::proof_state::classify(error),
        inspection::TargetAccessError::Database(error) => {
            super::super::native_catalog::catalog_database_error(error)
        }
        error => native_error(error),
    }
}

pub(super) fn content_error(error: evidence_access::source_runtime::ContentError) -> RuntimeError {
    use evidence_access::source_runtime::ContentError;
    match error {
        ContentError::Changed | ContentError::InvalidIdentity => conflict(),
        ContentError::Cancelled => cancelled(),
        ContentError::Io(error) => super::super::proof_state::classify(error),
    }
}

pub(super) fn collection_error(
    error: evidence_access::datasource_service::CollectionPlanError,
) -> RuntimeError {
    use evidence_access::datasource_service::{CollectionPlanError, DataSourceError};
    match error {
        CollectionPlanError::Io(error) | CollectionPlanError::Probe(DataSourceError::Io(error)) => {
            super::super::proof_state::classify(error)
        }
        CollectionPlanError::Cancelled => cancelled(),
        CollectionPlanError::Content(error) => content_error(error),
        CollectionPlanError::Lvm(pools::LvmError::Io(error)) => {
            super::super::proof_state::classify(error)
        }
        CollectionPlanError::MdRaid(error) => md_error(error.into()),
        CollectionPlanError::Btrfs(error) => btrfs_error(error),
        CollectionPlanError::MemberMismatch | CollectionPlanError::DuplicateIdentity => conflict(),
        error => native_error(error),
    }
}

pub(super) fn md_error(error: pools::MdRaidPlanError) -> RuntimeError {
    use evidence_access::storage_pools::MdRaidPlanError;
    match error {
        MdRaidPlanError::Io(error) => super::super::proof_state::classify(error),
        MdRaidPlanError::Database(error) => {
            super::super::native_catalog::catalog_database_error(error)
        }
        MdRaidPlanError::Cancelled => cancelled(),
        MdRaidPlanError::SourceContentChanged | MdRaidPlanError::InvalidContentIdentity => {
            conflict()
        }
        MdRaidPlanError::MdRaid(
            pools::MdRaidError::MemberCount { .. }
            | pools::MdRaidError::MissingMember(_)
            | pools::MdRaidError::EmptyMembers,
        ) => RuntimeError::missing(domain::structure::EvidenceRequirement::ReferencedContent),
        MdRaidPlanError::MdRaid(pools::MdRaidError::MetadataConflict(_)) => conflict(),
        error => native_error(error),
    }
}

pub(super) fn lvm_error(error: pools::LvmPlanError) -> RuntimeError {
    use evidence_access::storage_pools::LvmPlanError;
    match error {
        LvmPlanError::Busy => super::super::proof_state::classify(
            source_kernel::resources::ResourceError::Busy.into_io(),
        ),
        LvmPlanError::Io(error) => super::super::proof_state::classify(error),
        LvmPlanError::Database(error) => {
            super::super::native_catalog::catalog_database_error(error)
        }
        LvmPlanError::Cancelled => cancelled(),
        LvmPlanError::SourceContentChanged | LvmPlanError::InvalidContentIdentity => conflict(),
        error => native_error(error),
    }
}

pub(super) fn btrfs_error(error: pools::BtrfsSourceError) -> RuntimeError {
    use evidence_access::storage_pools::BtrfsSourceError;
    match error {
        BtrfsSourceError::Pool(pools::BtrfsPoolError::Incomplete) => {
            RuntimeError::missing(domain::structure::EvidenceRequirement::ReferencedContent)
        }
        BtrfsSourceError::Pool(pools::BtrfsPoolError::Conflict) | BtrfsSourceError::Identity => {
            conflict()
        }
        BtrfsSourceError::Cancelled => cancelled(),
        BtrfsSourceError::Content(error) => content_error(error),
        BtrfsSourceError::Io(error) => super::super::proof_state::classify(error),
        BtrfsSourceError::Database(error) => {
            super::super::native_catalog::catalog_database_error(error)
        }
        error => native_error(error),
    }
}

fn cancelled() -> RuntimeError {
    RuntimeError::cancelled(domain::structure::CancellationScope::Target)
}

#[cfg(test)]
#[path = "../../../tests/unit/native_discovery_resource_errors.rs"]
mod tests;
