use std::{collections::BTreeSet, path::Path, sync::atomic::AtomicBool};

use domain::structure::{
    CapabilityIntegrity, CapabilityRef, NamespaceCoverage, NamespacePage, NamespacePageEnd,
    SourceCaptureRef, TargetCoverage, TargetResult, TargetSelector, TargetStatus,
};
use persistence_sqlite::repositories::structure_namespace_checkpoint_repo::{
    NamespaceCheckpointRecord, StructureNamespaceCheckpointRepo,
};
use serde::{Deserialize, Serialize};
use source_kernel::source_runtime::snapshot_analysis::SnapshotAnalysisProof;

use super::super::{frontier::CapabilityEntry, ActivityDefinition, RuntimeError};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeNamespaceResult {
    pub capture: SourceCaptureRef,
    pub target: TargetSelector,
    pub coverage: NamespaceCoverage,
    pub checkpoint: NamespaceCheckpointRecord,
    pub verify_content: bool,
    pub page_bytes: u64,
    pub page_rows: u32,
    pub records_order: String,
    pub records_sha256: String,
    pub pages_sha256: String,
}

impl NativeNamespaceResult {
    pub fn validate_binding(
        &self,
        activity: &ActivityDefinition,
        capabilities: &[CapabilityEntry],
        target_results: &[TargetResult],
        proof: &SnapshotAnalysisProof,
    ) -> Result<(), RuntimeError> {
        self.coverage
            .validate()
            .map_err(|_| RuntimeError::InvalidOutput)?;
        let Some(TargetCoverage::Namespace(requested)) = &activity.requested_coverage else {
            return Err(RuntimeError::InvalidOutput);
        };
        let manifest = self
            .coverage
            .manifest
            .as_ref()
            .ok_or(RuntimeError::InvalidOutput)?;
        if activity.subject.target() != Some(&self.target)
            || requested.context != self.coverage.context
            || requested.root_id != self.coverage.root_id
            || requested.query_sha256 != self.coverage.query_sha256
            || requested.ordering_id != self.coverage.ordering_id
            || self.page_bytes == 0
            || self.verify_content
                != activity
                    .required_capabilities
                    .contains(&domain::structure::CapabilityKind::FileRange)
            || self.page_rows == 0
            || self.records_order != super::namespace_pages::NAMESPACE_RECORD_ORDER
            || !self.coverage.pages.is_empty()
            || self.checkpoint.next_page != manifest.page_count
            || self.checkpoint.next_ordinal
                != self
                    .coverage
                    .verified_objects()
                    .map_err(|_| RuntimeError::InvalidOutput)?
            || self.checkpoint.eof != manifest.eof_witness_sha256.is_some()
            || self.checkpoint.output_receipt.as_ref() != Some(&manifest.last_receipt_id)
            || self.checkpoint.last_page_sha256.as_ref() != Some(&manifest.last_page_sha256)
        {
            return Err(RuntimeError::InvalidOutput);
        }
        let expected = self.target_result(activity, proof)?;
        if target_results != [expected] {
            return Err(RuntimeError::InvalidOutput);
        }
        if capabilities != [self.capability(activity, proof)?] {
            return Err(RuntimeError::InvalidOutput);
        }
        Ok(())
    }

    pub fn pages<'a>(
        &'a self,
        root: &'a Path,
        cancel: &'a AtomicBool,
    ) -> Result<super::namespace_pages::NativeNamespacePages<'a>, RuntimeError> {
        self.coverage
            .validate()
            .map_err(|_| RuntimeError::InvalidOutput)?;
        if self.coverage.manifest.is_none()
            || self.records_order != super::namespace_pages::NAMESPACE_RECORD_ORDER
        {
            return Err(RuntimeError::InvalidOutput);
        }
        super::namespace_pages::NativeNamespacePages::new(self, root, cancel, None)
    }

    pub fn validate_stored(
        &self,
        connection: &rusqlite::Connection,
        root: &Path,
        cancel: &AtomicBool,
    ) -> Result<(), RuntimeError> {
        super::namespace_storage::validate(self, connection, root, cancel)
    }

    pub(super) fn target_result(
        &self,
        activity: &ActivityDefinition,
        proof: &SnapshotAnalysisProof,
    ) -> Result<TargetResult, RuntimeError> {
        let result = TargetResult {
            target_id: self
                .target
                .identity()
                .map_err(|_| RuntimeError::InvalidOutput)?,
            status: if self.checkpoint.eof {
                TargetStatus::Verified
            } else {
                TargetStatus::Partial
            },
            required_capabilities: activity.required_capabilities.clone(),
            coverage: TargetCoverage::Namespace(self.coverage.clone()),
            evidence_ids: BTreeSet::from([proof.receipt().id.clone()]),
            error: None,
        };
        result.validate().map_err(|_| RuntimeError::InvalidOutput)?;
        Ok(result)
    }

    pub(super) fn capability(
        &self,
        activity: &ActivityDefinition,
        proof: &SnapshotAnalysisProof,
    ) -> Result<CapabilityEntry, RuntimeError> {
        Ok(CapabilityEntry {
            capability: CapabilityRef::new(
                self.target
                    .identity()
                    .map_err(|_| RuntimeError::InvalidOutput)?,
                self.target.view_id().into(),
                domain::structure::CapabilityKind::Namespace,
                self.capture.source.revision,
                CapabilityIntegrity::NativeVerified {
                    verifier_id: proof.receipt().verifier_id.clone(),
                    witness_sha256: proof.receipt().output_sha256.clone(),
                },
                TargetCoverage::Namespace(self.coverage.clone()),
            )
            .map_err(|_| RuntimeError::InvalidOutput)?,
            scope_id: activity.scope_id.clone(),
            native_roles: BTreeSet::from(["native-namespace-page-result".into()]),
        })
    }
}

pub(super) fn coverage_page(
    page: &source_kernel::source_runtime::namespace_snapshot::NamespaceSnapshotPage,
    input_cursor: Option<String>,
) -> Result<NamespacePage, RuntimeError> {
    let end = match (&page.next_cursor, &page.eof_witness) {
        (Some(cursor), None) => NamespacePageEnd::More {
            cursor: cursor.clone(),
        },
        (None, Some(witness_sha256)) => NamespacePageEnd::Eof {
            witness_sha256: witness_sha256.clone(),
        },
        _ => return Err(RuntimeError::InvalidOutput),
    };
    Ok(NamespacePage {
        input_cursor,
        first_ordinal: page.first_ordinal,
        object_count: page.entries.len() as u64,
        page_sha256: page.page_sha256.clone(),
        verified: true,
        end,
    })
}

pub(super) fn require_checkpoint(
    result: &NativeNamespaceResult,
    connection: &rusqlite::Connection,
) -> Result<(), RuntimeError> {
    if StructureNamespaceCheckpointRepo::new(connection)
        .get(
            &result.checkpoint.case_id,
            &result.checkpoint.run_id,
            &result.checkpoint.target_id,
        )?
        .as_ref()
        != Some(&result.checkpoint)
    {
        return Err(RuntimeError::InvalidOutput);
    }
    Ok(())
}
