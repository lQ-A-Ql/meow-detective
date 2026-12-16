use std::collections::BTreeMap;

use domain::{
    evidence_lineage::{EvidenceRef, EvidenceScope, SupportGroup, SupportMember, SupportSemantics},
    structure::{NativeMappingRef, ReadOperation, StorageObjectVersion, VerificationReceipt},
};

use super::super::{LineagePublicationError, LineagePublicationResult};

pub(super) struct NativeVersionResolver {
    versions: BTreeMap<String, StorageObjectVersion>,
    _reservation: source_kernel::resource_budget::ResourcePermit,
}

impl NativeVersionResolver {
    pub fn new(
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        receipt: &VerificationReceipt,
    ) -> LineagePublicationResult<Self> {
        let mut versions = BTreeMap::new();
        for source in &receipt.dependency_revisions {
            if let Some(version) =
                source_kernel::source_runtime::object_version::for_revision(connection, source)?
            {
                if version.owner_source_id != source.source_id
                    || version
                        .parent_source_revisions
                        .iter()
                        .any(|parent| !receipt.dependency_revisions.contains(parent))
                {
                    return Err(LineagePublicationError::Binding);
                }
                versions.insert(version.id.0.clone(), version);
            }
        }
        let bytes = serde_json::to_vec(&versions)?.len() as u64 * 2;
        let reservation = source_kernel::resource_budget::current_pool().acquire(
            source_kernel::resource_budget::Resources {
                bytes,
                metadata: bytes,
                ..Default::default()
            },
            None,
        )?;
        Ok(Self {
            versions,
            _reservation: reservation,
        })
    }

    pub fn require(&self, mapping: &NativeMappingRef) -> LineagePublicationResult<()> {
        let version = self
            .versions
            .get(&mapping.object_version.0)
            .ok_or(LineagePublicationError::Binding)?;
        if version.mapping_sha256 != mapping.mapping_sha256
            || version
                .native_versions
                .iter()
                .any(|native| !mapping.native_versions.contains(native))
        {
            return Err(LineagePublicationError::Binding);
        }
        Ok(())
    }
}

pub(super) fn hole_support(
    case_id: &str,
    operation: &ReadOperation,
    scope: EvidenceScope,
) -> LineagePublicationResult<Option<SupportGroup>> {
    match operation {
        ReadOperation::NativeZero { mapping, .. } => Ok(Some(SupportGroup::new(
            scope,
            SupportSemantics::AllRequired,
            vec![SupportMember::new(
                EvidenceRef::object_version(case_id, mapping.object_version.clone())?,
                "mapping-metadata",
                EvidenceScope::subject(),
                None,
            )?],
        )?)),
        _ => Ok(None),
    }
}
