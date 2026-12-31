use std::{collections::HashSet, path::Path, sync::atomic::AtomicBool};

use domain::evidence_lineage::{
    Confidence, EvidenceRef, EvidenceScope, LineageRelationKind, VerificationKind,
};
use domain::{ArtifactId, FileEntryId};
use persistence_source::{
    runtime::{open_source_read_only, StorageRuntimeError},
    store::{ArtifactRecord, StorageError},
};
use persistence_sqlite::repositories::EvidenceLineageRepo;
use persistence_sqlite::repositories::SnapshotExecutionEvidence;

use super::{
    definition::{append, Fact},
    preparation::LineagePreparation,
    LineagePublicationError, LineagePublicationResult,
};
use crate::structure_runtime::LayerAnalysisResult;

pub(super) fn prepare(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    result: &LayerAnalysisResult,
    cancel: &AtomicBool,
    prepared: &mut LineagePreparation,
) -> LineagePublicationResult<()> {
    let mut evidence =
        SnapshotExecutionEvidence::analysis(&result.receipt, &result.profile_id, &result.details)?;
    let mut inputs = vec![];
    let mut baseline_reference = None;
    if result.profile_id == crate::structure_runtime::native_processing::NATIVE_PROCESSING_ADAPTER {
        let processing: crate::runs::NativeProcessingResult =
            serde_json::from_value(result.details.clone())?;
        if let Some(baseline) = processing.manifest.baseline {
            let stored = persistence_source::analysis_results::read_analysis_result(
                root,
                &result.source_revision,
                &baseline.receipt_id,
            )?;
            let confirmed = persistence_sqlite::repositories::StructureReceiptRepo::new(connection)
                .confirmed_snapshot(&result.source_revision.case_id, &baseline.receipt_id)?
                .ok_or(LineagePublicationError::Binding)?;
            if stored.reference != baseline || stored.receipt != confirmed {
                return Err(LineagePublicationError::Binding);
            }
            inputs.push(
                EvidenceLineageRepo::new(connection)
                    .analysis_output_assertion(&confirmed)?
                    .ok_or(LineagePublicationError::Binding)?,
            );
            baseline_reference = Some(baseline);
        }
    }
    append(
        prepared,
        Fact {
            subject: EvidenceRef::source_revision(result.source_revision.clone())?,
            predicate: "native-analysis-output",
            native_identity: None,
            scope: EvidenceScope::subject(),
            inputs,
            support_groups: vec![],
            native_versions: vec![],
            confidence: Confidence::Candidate,
            rule: "explicit-analysis-output-v1",
            relation: if baseline_reference.is_some() {
                LineageRelationKind::ContentDependency
            } else {
                LineageRelationKind::Observation
            },
            verification: VerificationKind::MetadataAnalysis,
            coverage: None,
            payload: serde_json::json!({"profile":result.profile_id,
                "processingKind":result.details["kind"],
                "sourceRevision":result.source_revision}),
            record: Some(serde_json::json!({
                "outputSha256":result.receipt.output_sha256,
                "baseline":baseline_reference,
            })),
        },
    )?;
    if result.profile_id == crate::structure_runtime::native_topology::NATIVE_TOPOLOGY_ADAPTER {
        super::topology::prepare(result, prepared)?;
    }
    if evidence.requires_artifacts() {
        artifacts(connection, root, result, cancel, prepared, &mut evidence)?;
    }
    if evidence.requires_timeline() {
        evidence_lineage::prepare_timeline(
            root,
            &result.source_revision,
            &result.details["kind"],
            cancel,
            prepared,
            &mut evidence,
        )?;
    }
    evidence.finish()?;
    prepared.snapshot = Some(evidence);
    Ok(())
}

fn artifacts(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    result: &LayerAnalysisResult,
    cancel: &AtomicBool,
    prepared: &mut LineagePreparation,
    evidence: &mut SnapshotExecutionEvidence,
) -> LineagePublicationResult<()> {
    let native = open_source_read_only(root, &result.source_revision.source_id)?;
    let snapshot = native.snapshot();
    let catalog = native.catalog_handle(&result.source_revision.source_id)?;
    let catalog_snapshot = catalog.snapshot();
    let version = source_kernel::source_runtime::object_version_for_revision(
        connection,
        &result.source_revision,
    )?;
    let mut cursor = None;
    loop {
        evidence_core::reader::check_read_control(cancel, prepared.deadline_unix_ms())?;
        let _page_memory = source_kernel::resources::current_pool().try_acquire(
            source_kernel::resources::Resources {
                bytes: prepared
                    .page_bytes()
                    .checked_mul(3)
                    .ok_or(LineagePublicationError::Binding)?,
                ..Default::default()
            },
            Some(cancel),
        )?;
        let page = native
            .artifact_list_by_source_bounded(
                &snapshot,
                &result.source_revision.source_id,
                cursor.as_deref(),
                prepared.page_rows() as u32,
                prepared.page_bytes(),
            )
            .map_err(|error| match error {
                StorageRuntimeError::Source(StorageError::ReadPageLimit { bytes, limit }) => {
                    LineagePublicationError::Resource(
                        source_kernel::resources::ResourceError::Limit {
                            resource: domain::structure::ResourceKind::Bytes,
                            required: bytes as u64,
                            limit: limit as u64,
                        },
                    )
                }
                error => LineagePublicationError::Storage(error),
            })?;
        let mut checked_files = HashSet::new();
        for record in &page.records {
            if let Some(id) = record.source_object_id.as_deref() {
                if checked_files.insert(id)
                    && !catalog.catalog_contains(
                        &catalog_snapshot,
                        &result.source_revision.source_id,
                        id,
                    )?
                {
                    return Err(LineagePublicationError::Binding);
                }
            }
            append_artifact(prepared, evidence, record, result, version.as_ref())?;
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    Ok(())
}

fn append_artifact(
    prepared: &mut LineagePreparation,
    evidence: &mut SnapshotExecutionEvidence,
    record: &ArtifactRecord,
    result: &LayerAnalysisResult,
    version: Option<&domain::structure::StorageObjectVersion>,
) -> LineagePublicationResult<()> {
    let source = &result.source_revision;
    let raw_record = serde_json::to_value(record)?;
    evidence.begin_membership_page();
    let bytes = evidence.artifact_record(&raw_record)?;
    let record_sha256 = infrastructure::hashing::sha256_bytes(&bytes);
    let generation = prepared.receipt.generation().clone();
    let mut inputs = vec![EvidenceRef::source_revision(source.clone())?];
    if let Some(id) = &record.source_object_id {
        inputs.push(EvidenceRef::file(
            generation.clone(),
            FileEntryId(id.clone()),
        )?);
    }
    if let Some(version) = version {
        inputs.push(EvidenceRef::object_version(
            &source.case_id,
            version.id.clone(),
        )?);
    }
    append(
        prepared,
        Fact {
            subject: EvidenceRef::artifact(generation, ArtifactId(record.id.clone()))?,
            predicate: "native-parser-record",
            native_identity: None,
            scope: EvidenceScope::subject(),
            inputs,
            support_groups: vec![],
            native_versions: version
                .map_or_else(Vec::new, |version| version.native_versions.clone()),
            confidence: Confidence::Candidate,
            rule: "native-artifact-record-set-v1",
            relation: LineageRelationKind::ContentDependency,
            verification: VerificationKind::MetadataAnalysis,
            coverage: None,
            payload: serde_json::json!({"recordType":record.artifact_type,
            "processingKind":result.details["kind"],
            "contentSha256":record.content_sha256,"sourceObjectId":record.source_object_id,
            "extractorId":record.attrs["extractorId"],"extractorVersion":record.attrs["extractorVersion"],
            "recordSha256":record_sha256}),
            record: Some(raw_record),
        },
    )
}
