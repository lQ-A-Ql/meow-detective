use std::{collections::HashMap, path::Path, sync::atomic::AtomicBool};

use domain::evidence_lineage::{
    Confidence, EvidenceRef, EvidenceScope, LineageRelationKind, VerificationKind,
};
use persistence_source::{
    fjall::SourceReadSnapshot,
    runtime::{open_source_read_only, ReadOnlySourceStorageHandle},
};
use persistence_sqlite::repositories::evidence_lineage_repo::SnapshotExecutionEvidence;

use super::{
    definition::{append, Fact},
    preparation::LineagePreparation,
    LineagePublicationError, LineagePublicationResult,
};

pub(super) fn prepare(
    root: &Path,
    result: &crate::structure_runtime::LayerAnalysisResult,
    cancel: &AtomicBool,
    prepared: &mut LineagePreparation,
    evidence: &mut SnapshotExecutionEvidence,
) -> LineagePublicationResult<()> {
    let source = &result.source_revision;
    let native = open_source_read_only(root, &source.source_id)?;
    let snapshot = native.snapshot();
    let catalog = native.catalog_handle(&source.source_id)?;
    let catalog_snapshot = catalog.snapshot();
    let generation = prepared.receipt.generation().clone();
    let mut cursor = None;
    loop {
        evidence_core::reader::check_read_control(cancel, prepared.deadline_unix_ms())?;
        let _memory = source_kernel::resource_budget::current_pool().acquire(
            source_kernel::resource_budget::Resources {
                bytes: prepared
                    .page_bytes()
                    .checked_mul(3)
                    .ok_or(LineagePublicationError::Binding)?,
                ..Default::default()
            },
            Some(cancel),
        )?;
        let page = native.timeline_scan_by_source_bounded(
            &snapshot,
            &source.source_id,
            cursor.as_deref(),
            prepared.page_rows(),
            prepared.page_bytes(),
        )?;
        let mut parents = HashMap::new();
        for record in &page.records {
            let parent = match parents.entry(record.source_object_id.as_str()) {
                std::collections::hash_map::Entry::Occupied(parent) => parent.into_mut(),
                std::collections::hash_map::Entry::Vacant(parent) => parent.insert(resolve_parent(
                    &native,
                    &snapshot,
                    &catalog,
                    &catalog_snapshot,
                    &generation,
                    &record.source_object_id,
                )?),
            };
            let raw = serde_json::to_value(record)?;
            let digest = infrastructure::hashing::sha256_bytes(&serde_json::to_vec(&raw)?);
            evidence.begin_membership_page();
            evidence.timeline_record(&raw)?;
            append(
                prepared,
                Fact {
                    subject: EvidenceRef::timeline(
                        generation.clone(),
                        domain::TimelineEventId(record.id.clone()),
                    )?,
                    predicate: "native-timeline-record",
                    native_identity: None,
                    scope: EvidenceScope::subject(),
                    inputs: vec![parent.clone()],
                    support_groups: vec![],
                    native_versions: vec![],
                    confidence: Confidence::Candidate,
                    rule: "native-timeline-parent-v1",
                    relation: LineageRelationKind::ContentDependency,
                    verification: VerificationKind::MetadataAnalysis,
                    coverage: None,
                    payload: serde_json::json!({
                        "recordSha256":digest, "sourceObjectId":record.source_object_id,
                        "processingKind":result.details["kind"],
                        "eventParserId":record.parser_id,"eventParserVersion":record.parser_version,
                        "parentKind":parent.kind(),
                        "sourceEventReason":(parent.kind() == domain::evidence_lineage::EvidenceKind::SourceRevision)
                            .then_some("producer identifies the source revision"),
                    }),
                    record: Some(raw),
                },
            )?;
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    Ok(())
}

fn resolve_parent(
    native: &ReadOnlySourceStorageHandle,
    snapshot: &SourceReadSnapshot,
    catalog: &ReadOnlySourceStorageHandle,
    catalog_snapshot: &SourceReadSnapshot,
    generation: &domain::evidence_lineage::GenerationRef,
    object_id: &str,
) -> LineagePublicationResult<EvidenceRef> {
    let source = generation.source_revision();
    let file = catalog.catalog_contains(catalog_snapshot, &source.source_id, object_id)?;
    let artifact = native.artifact_contains(snapshot, &source.source_id, object_id)?;
    Ok(match (file, artifact) {
        (true, false) => {
            EvidenceRef::file(generation.clone(), domain::FileEntryId(object_id.into()))?
        }
        (false, true) => {
            EvidenceRef::artifact(generation.clone(), domain::ArtifactId(object_id.into()))?
        }
        (false, false) if object_id == source.source_id => {
            EvidenceRef::source_revision(source.clone())?
        }
        _ => return Err(LineagePublicationError::Binding),
    })
}
