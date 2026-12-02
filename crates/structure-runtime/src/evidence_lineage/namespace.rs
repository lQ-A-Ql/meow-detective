use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use domain::evidence_lineage::{
    Confidence, EvidenceRef, EvidenceScope, LineageRelationKind, VerificationKind,
};
use domain::structure::TargetCoverage;
use persistence_sqlite::repositories::evidence_lineage_repo::SnapshotExecutionEvidence;

use super::{
    definition::{append, Fact},
    preparation::LineagePreparation,
    LineagePublicationError, LineagePublicationResult,
};
use crate::structure_runtime::native_catalog::NativeNamespaceResult;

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
    let mut pages = result.pages(root, cancel).map_err(std::io::Error::other)?;
    while let Some(stored) = pages.next_page().map_err(std::io::Error::other)? {
        evidence_core::reader::check_read_control(cancel, prepared.deadline_unix_ms())?;
        let page = stored.page;
        for entry in page.entries.into_iter().rev() {
            let record = serde_json::to_value(&entry)?;
            evidence.begin_membership_page();
            evidence.namespace_record(&record)?;
            let record_sha256 = infrastructure::hashing::sha256_bytes(&serde_json::to_vec(&entry)?);
            let payload = serde_json::json!({"fileEntryId":entry.id,"snapshotId":page.snapshot_id,
                "recordSha256":record_sha256});
            append(
                prepared,
                Fact {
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
                },
            )?;
        }
    }
    pages.finish().map_err(std::io::Error::other)?;
    Ok(())
}
