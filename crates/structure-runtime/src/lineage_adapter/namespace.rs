use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use domain::evidence_lineage::{
    Confidence, EvidenceRef, EvidenceScope, LineageRelationKind, VerificationKind,
};
use domain::structure::TargetCoverage;
use persistence_sqlite::repositories::SnapshotExecutionEvidence;
use source_kernel::resources::current_pool;
use source_kernel::resources::Resources;

use super::{
    definition::{append, Fact},
    preparation::LineagePreparation,
    LineagePublicationError, LineagePublicationResult,
};
use crate::structure_runtime::native_catalog::NativeNamespaceResult;
use crate::structure_runtime::{RunResourceError, RuntimeError};

pub(super) fn fact_working_set_bytes(page_bytes: u64) -> Option<u64> {
    page_bytes.checked_mul(4)
}

pub(super) fn prepare(
    root: &Path,
    result: &NativeNamespaceResult,
    cancel: &AtomicBool,
    prepared: &mut LineagePreparation,
    evidence: &mut SnapshotExecutionEvidence,
) -> LineagePublicationResult<()> {
    let coverage = Arc::new(TargetCoverage::Namespace(result.coverage.clone()));
    let generation = prepared.receipt.generation().clone();
    let scope = EvidenceScope::for_coverage(&coverage)?;
    append(
        prepared,
        Fact {
            subject: EvidenceRef::target(
                generation.clone(),
                result
                    .target
                    .identity()
                    .map_err(|_| LineagePublicationError::Binding)?,
            )?,
            predicate: "verified-namespace",
            native_identity: None,
            scope: scope.clone(),
            inputs: vec![EvidenceRef::source_revision(result.capture.source.clone())?],
            support_groups: vec![],
            native_versions: vec![],
            confidence: Confidence::Corroborated,
            rule: "native-namespace-pages-v1",
            relation: LineageRelationKind::Observation,
            verification: VerificationKind::NamespaceCoverage,
            coverage: Some(coverage.clone()),
            payload: serde_json::json!({"target":result.target,
            "verifiedObjects":result.checkpoint.verified_objects,"eof":result.checkpoint.eof}),
            record: None,
        },
    )?;
    let mut pages = result.pages(root, cancel).map_err(namespace_page_error)?;
    while let Some(stored) = pages.next_page().map_err(namespace_page_error)? {
        evidence_core::reader::check_read_control(cancel, prepared.deadline_unix_ms())?;
        let _page_memory = current_pool().try_acquire(
            Resources {
                bytes: fact_working_set_bytes(prepared.page_bytes())
                    .ok_or(LineagePublicationError::Binding)?,
                ..Default::default()
            },
            Some(cancel),
        )?;
        let page = stored.page;
        let mut facts = Vec::with_capacity(page.entries.len());
        for entry in page.entries.into_iter().rev() {
            let record = serde_json::to_value(&entry)?;
            evidence.begin_membership_page();
            let bytes = evidence.namespace_record(&record)?;
            let record_sha256 = infrastructure::hashing::sha256_bytes(&bytes);
            let payload = serde_json::json!({"fileEntryId":entry.id,"snapshotId":page.snapshot_id,
                "recordSha256":record_sha256});
            facts.push(Fact {
                subject: EvidenceRef::file(generation.clone(), entry.id)?,
                predicate: "native-namespace-record",
                native_identity: None,
                scope: EvidenceScope::subject(),
                inputs: vec![EvidenceRef::source_revision(result.capture.source.clone())?],
                support_groups: vec![],
                native_versions: vec![],
                confidence: Confidence::Corroborated,
                rule: "native-namespace-membership-v1",
                relation: LineageRelationKind::Observation,
                verification: VerificationKind::NativeConsistency,
                coverage: None,
                payload,
                record: Some(record),
            });
        }
        let binding: &super::LineageBinding = prepared;
        let facts = evidence_lineage::prepare_records(
            facts,
            cancel,
            prepared.deadline_unix_ms(),
            |fact| super::definition::prepare(binding, fact),
        )?;
        for fact in facts {
            prepared.push_fact(fact)?;
        }
    }
    pages.finish().map_err(namespace_page_error)?;
    Ok(())
}

fn namespace_page_error(error: RuntimeError) -> LineagePublicationError {
    match error {
        RuntimeError::Resources(RunResourceError::Admission(error)) => error.into(),
        RuntimeError::Io(error) => error.into(),
        error => std::io::Error::other(error).into(),
    }
}

#[cfg(test)]
#[path = "../../tests/unit/lineage_namespace_errors.rs"]
mod tests;
