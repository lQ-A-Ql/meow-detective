use std::{path::Path, sync::atomic::AtomicBool};

use domain::evidence_lineage::{
    Confidence, EvidenceKind, EvidenceRef, EvidenceScope, LineageRelationKind, VerificationKind,
};
use import_core::native_processing_service::{NativeProcessingKind, NativeProcessingResult};
use persistence_source::{fjall::ScanDirection, runtime::open_source_read_only};
use rusqlite::{params, Transaction};

use super::{
    definition::{append, Fact},
    pages::PreparedFact,
    preparation::LineagePreparation,
    LineagePublicationError, LineagePublicationResult,
};

pub(super) fn prepare_timeline(
    root: &Path,
    result: &crate::structure_runtime::LayerAnalysisResult,
    cancel: &AtomicBool,
    prepared: &mut LineagePreparation,
) -> LineagePublicationResult<()> {
    if result.profile_id != crate::structure_runtime::native_processing::NATIVE_PROCESSING_ADAPTER {
        return Ok(());
    }
    let processing: NativeProcessingResult = serde_json::from_value(result.details.clone())?;
    if processing.kind != NativeProcessingKind::Timeline {
        return Ok(());
    }
    let source = &result.source_revision;
    let native = open_source_read_only(root, &source.source_id)?;
    let snapshot = native.snapshot();
    let mut cursor = None;
    loop {
        evidence_core::reader::check_read_control(cancel, prepared.deadline_unix_ms())?;
        let page = native.timeline_list_by_time(
            &snapshot,
            &source.source_id,
            cursor.as_deref(),
            ScanDirection::Forward,
            prepared.page_rows(),
        )?;
        for record in page.records {
            append(
                prepared,
                Fact {
                    subject: EvidenceRef::source_revision(source.clone())?,
                    predicate: "native-analysis-object-link",
                    native_identity: Some(record.id.clone()),
                    scope: EvidenceScope::subject(),
                    inputs: vec![],
                    support_groups: vec![],
                    native_versions: vec![],
                    confidence: Confidence::Candidate,
                    rule: "native-timeline-source-projection-v1",
                    relation: LineageRelationKind::Observation,
                    verification: VerificationKind::MetadataAnalysis,
                    coverage: None,
                    payload: serde_json::json!({
                        "analysisObjectId":record.id,"analysisKind":"timeline_event",
                    }),
                    record: None,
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

pub(super) fn project(tx: &Transaction<'_>, fact: &PreparedFact) -> LineagePublicationResult<()> {
    let definition = fact.version.definition();
    let (id, kind) = if definition.subject.kind() == EvidenceKind::Artifact {
        (
            definition
                .subject
                .local_id()
                .ok_or(LineagePublicationError::Binding)?,
            "artifact",
        )
    } else if definition.predicate == "native-analysis-object-link" {
        (
            definition.payload["analysisObjectId"]
                .as_str()
                .ok_or(LineagePublicationError::Binding)?,
            definition.payload["analysisKind"]
                .as_str()
                .ok_or(LineagePublicationError::Binding)?,
        )
    } else {
        return Ok(());
    };
    let source = definition
        .subject
        .source()
        .ok_or(LineagePublicationError::Binding)?;
    let environment_id = format!("source:{}@{}", source.source_id, source.revision);
    tx.execute(
        "INSERT INTO environment_objects(id,case_id,object_kind,name,identity_state,status,provenance_json)
         SELECT ?1,case_id,'os_instance',name,'candidate','ready',?3 FROM data_sources WHERE id=?2
         ON CONFLICT(id) DO NOTHING",
        params![environment_id,source.source_id,
            serde_json::json!({"dataSourceId":source.source_id,"sourceRevision":source,
                "projection":"source_revision_index"}).to_string()],
    ).map_err(persistence_sqlite::DbError::from)?;
    tx.execute(
        "INSERT INTO analysis_object_links(analysis_object_id,analysis_kind,environment_object_id,
            storage_object_id,evidence_source_id,relation_kind,provenance_assertion_id)
         SELECT ?1,?2,?3,NULL,?4,'observed_on',NULL WHERE NOT EXISTS(
            SELECT 1 FROM analysis_object_links WHERE analysis_object_id=?1 AND analysis_kind=?2
                AND environment_object_id=?3 AND evidence_source_id=?4 AND relation_kind='observed_on')",
        params![id,kind,environment_id,source.source_id],
    ).map_err(persistence_sqlite::DbError::from)?;
    Ok(())
}
