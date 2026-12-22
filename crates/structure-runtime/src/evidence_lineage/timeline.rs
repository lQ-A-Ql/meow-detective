use std::{path::Path, sync::atomic::AtomicBool};

use domain::evidence_lineage::EvidenceRef;
use persistence_source::{runtime::open_source_read_only, store::TimelineParentKind};
use persistence_sqlite::repositories::SnapshotExecutionEvidence;

use super::{
    preparation::LineagePreparation, timeline_batch::TimelineBatch, LineagePublicationError,
    LineagePublicationResult,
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
    let generation = prepared.receipt.generation().clone();
    let mut cursor = None;
    let mut previous_parent = None;
    loop {
        evidence_core::reader::check_read_control(cancel, prepared.deadline_unix_ms())?;
        let page = native.timeline_scan_by_source_bounded(
            &snapshot,
            &source.source_id,
            cursor.as_deref(),
            prepared.page_rows(),
            prepared.page_bytes(),
        )?;
        let mut inputs = Vec::with_capacity(page.records.len());
        for record in page.records {
            if !previous_parent.as_ref().is_some_and(|(id, kind)| {
                id == &record.source_object_id && *kind == record.parent_kind
            }) {
                native.require_timeline_parent(&snapshot, &record)?;
                previous_parent = Some((record.source_object_id.clone(), record.parent_kind));
            }
            let parent = match record.parent_kind {
                TimelineParentKind::File => EvidenceRef::file(
                    generation.clone(),
                    domain::FileEntryId(record.source_object_id.clone()),
                )?,
                TimelineParentKind::Artifact => EvidenceRef::artifact(
                    generation.clone(),
                    domain::ArtifactId(record.source_object_id.clone()),
                )?,
                TimelineParentKind::SourceRevision => EvidenceRef::source_revision(source.clone())?,
            };
            inputs.push((record, parent));
        }
        let completed = TimelineBatch {
            binding: prepared,
            generation: &generation,
            processing_kind: &result.details["kind"],
            cancel,
            deadline_unix_ms: prepared.deadline_unix_ms(),
        }
        .prepare(inputs)?;
        for fact in completed {
            evidence.begin_membership_page();
            evidence.timeline_record(
                fact.fact()
                    .record
                    .as_ref()
                    .ok_or(LineagePublicationError::Binding)?,
            )?;
            prepared.push_fact(fact)?;
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    Ok(())
}
