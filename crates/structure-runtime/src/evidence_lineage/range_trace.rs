use std::{path::Path, sync::atomic::AtomicBool};

mod spool;
mod support;
mod versions;

use super::{
    definition::{append, Fact},
    preparation::LineagePreparation,
    LineagePublicationError, LineagePublicationResult,
};
use crate::structure_runtime::{
    native_read_trace::{
        NativeTraceCursor, NativeTraceOutcome, NativeTraceReader, NativeTraceRecord,
    },
    ActivityDefinition,
};
use domain::{
    evidence_lineage::{
        Confidence, EvidenceRef, EvidenceScope, LineageRelationKind, VerificationKind,
    },
    structure::{NativeReadTraceKind, ReadOperation, ReadVerification, VerificationReceipt},
};

pub(super) fn prepare(
    connection: &rusqlite::Connection,
    activity: &ActivityDefinition,
    receipt: &VerificationReceipt,
    root: &Path,
    cancel: &AtomicBool,
    prepared: &mut LineagePreparation,
) -> LineagePublicationResult<()> {
    let Some(mut reader) = NativeTraceReader::open(root, receipt)? else {
        return Ok(());
    };
    let versions = versions::NativeVersionResolver::new(connection, receipt)?;
    let mut spool = spool::Spool::new(
        connection,
        root,
        receipt,
        prepared,
        reader.manifest().event_count,
        cancel,
    )?;
    let mut cursor = Some(reader.manifest().last_page.clone());
    while let Some(page) = reader.next_page()? {
        let locator = cursor.take().ok_or(LineagePublicationError::Binding)?;
        spool.authenticated_page(&page, &locator)?;
        for (offset, record) in page.records.iter().enumerate() {
            evidence_core::reader::check_read_control(cancel, prepared.deadline_unix_ms())?;
            let plan = reader.plan_for(record)?;
            let node = plan
                .operations
                .iter()
                .find(|node| node.id == record.attempt.operation_id)
                .ok_or(LineagePublicationError::Binding)?;
            record
                .attempt
                .validate_native_inputs(&node.operation, &receipt.dependency_revisions)
                .map_err(|_| LineagePublicationError::Binding)?;
            if record.attempt.range.start() < node.output_range.start()
                || record.attempt.range.end() > node.output_range.end()
                || (record.attempt.kind == NativeReadTraceKind::Leaf
                    && !matches!(&node.operation, ReadOperation::ReadBackingRange { backing, .. }
                        if record.attempt.backing.as_ref() == Some(backing)))
            {
                return Err(LineagePublicationError::Binding);
            }
            if let Some(mapping) = node.operation.mapping() {
                versions.require(mapping)?;
            }
            append_record(
                prepared,
                activity,
                receipt,
                record,
                node,
                (&locator, offset),
            )?;
        }
        cursor = page.previous.clone();
    }
    support::prepare(
        activity,
        receipt,
        connection,
        cancel,
        prepared,
        &spool,
        &mut reader,
    )?;
    Ok(())
}

fn append_record(
    prepared: &mut LineagePreparation,
    activity: &ActivityDefinition,
    receipt: &VerificationReceipt,
    record: &NativeTraceRecord,
    node: &domain::structure::ReadOperationNode,
    location: (&NativeTraceCursor, usize),
) -> LineagePublicationResult<()> {
    let fact = observation(prepared, activity, receipt, record, node, location)?;
    append(prepared, fact)
}

fn observation(
    binding: &super::pages::LineageBinding,
    activity: &ActivityDefinition,
    receipt: &VerificationReceipt,
    record: &NativeTraceRecord,
    node: &domain::structure::ReadOperationNode,
    location: (&NativeTraceCursor, usize),
) -> LineagePublicationResult<Fact> {
    let payload = semantic_payload(record, &node.view_id);
    let target = activity
        .subject
        .target()
        .ok_or(LineagePublicationError::Binding)?;
    let mut inputs: Vec<_> = record
        .attempt
        .backing
        .as_ref()
        .map(|backing| EvidenceRef::source_revision(backing.capture.source.clone()))
        .transpose()?
        .into_iter()
        .collect();
    if let Some(mapping) = node.operation.mapping() {
        inputs.push(EvidenceRef::object_version(
            &receipt.source_revision.case_id,
            mapping.object_version.clone(),
        )?);
    }
    let fact = Fact {
        subject: EvidenceRef::target(
            binding.receipt.generation().clone(),
            target
                .identity()
                .map_err(|_| LineagePublicationError::Binding)?,
        )?,
        predicate: "native-read-attempt",
        native_identity: Some(serde_json::to_string(&(
            &record.attempt.plan_sha256,
            &record.attempt.operation_id,
            record.attempt.range,
            record.attempt.kind,
            &record.attempt.role,
            record.attempt.slot,
        ))?),
        scope: EvidenceScope::bytes(receipt.ranges.clone())?,
        inputs,
        support_groups: vec![],
        native_versions: node
            .operation
            .mapping()
            .map_or_else(Vec::new, |mapping| mapping.native_versions.clone()),
        confidence: if matches!(&record.outcome, NativeTraceOutcome::Succeeded { .. }) {
            Confidence::Corroborated
        } else {
            Confidence::Candidate
        },
        rule: "authenticated-native-read-attempt-v1",
        relation: LineageRelationKind::Observation,
        verification: verification(receipt),
        coverage: None,
        payload,
        record: Some(serde_json::json!({
            "trace":receipt.native_trace, "page":location.0, "offset":location.1, "event":record,
        })),
    };
    Ok(fact)
}

fn semantic_payload(record: &NativeTraceRecord, view_id: &str) -> serde_json::Value {
    let outcome = match &record.outcome {
        NativeTraceOutcome::Succeeded { result } => serde_json::json!({
            "status":"succeeded", "bytesRead":result.bytes_read, "outputSha256":result.output_sha256,
        }),
        NativeTraceOutcome::Failed {
            bytes_read,
            error_kind,
            os_code,
            ..
        } => serde_json::json!({
            "status":"failed", "bytesRead":bytes_read, "errorKind":error_kind, "osCode":os_code,
        }),
    };
    serde_json::json!({
        "planSha256":record.attempt.plan_sha256, "operationId":record.attempt.operation_id,
        "viewId":view_id, "range":record.attempt.range, "role":record.attempt.role,
        "slot":record.attempt.slot, "algorithm":record.attempt.algorithm,
        "backing":record.attempt.backing, "kind":record.attempt.kind, "outcome":outcome,
    })
}

pub(super) fn verification(receipt: &VerificationReceipt) -> VerificationKind {
    match receipt.verification {
        ReadVerification::ContentDigest => VerificationKind::ContentDigest,
        ReadVerification::NativeChecksum => VerificationKind::NativeChecksum,
        ReadVerification::RangeCoverage => VerificationKind::RangeCoverage,
    }
}
