use std::collections::BTreeSet;

use analysis_core::analysis_service::{
    extract_linux_candidate, linux_evidence_candidate, AnalysisServiceError, EvidenceCandidate,
    ExtractionOutcome, MAX_ANALYSIS_SOURCE_BYTES,
};
use domain::{
    structure::{
        CancellationScope, CapabilityKind, ConflictReason, EvidenceRequirement, MetadataFailure,
        SourceRevisionRef, TargetFailure,
    },
    DataSourceId, DataSourcePlatform,
};
use evidence_access::file_service::{
    read_file_bytes_for_case, FileServiceError, SourceReadContext,
};
use persistence_source::repositories::FileRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use serde_json::{json, Value};

use crate::structure_runtime::{analysis_pages::GuestInputPage, ExecutionContext, RuntimeError};

use super::{check_bytes, database_error, serialized_bytes};

pub(super) fn analyze(
    context: &ExecutionContext<'_>,
    source: &SourceRevisionRef,
    page: &GuestInputPage,
    input_capability_ids: &BTreeSet<String>,
) -> Result<Value, RuntimeError> {
    super::source::validate(context, source)?;
    context.check_active()?;
    let source_id = DataSourceId(source.source_id.clone());
    let control = open_linux_control(context, &source_id)?;
    let scope = evidence_access::source_runtime::acquire_catalog_scope(
        &context.connection,
        context.case_root,
        source,
    )
    .map_err(|error| super::super::proof_state::classify(std::io::Error::other(error)))?;
    let mut reader =
        SourceReadContext::new_bound(&control, &context.connection, context.case_root, scope)
            .map_err(file_error)?;
    let mut writer = super::super::analysis_pages::PageWriter::new(
        context,
        source,
        "guest-linux-results/1",
        input_capability_ids.clone(),
    )?;
    let mut rows = 0u64;
    for input in &page.candidates.entries {
        let domain::structure::TargetSelector::File { file_entry_id, .. } = &input.selector else {
            return Err(RuntimeError::InvalidDefinition);
        };
        let proof = context
            .input_proofs
            .get(&input.entry.capability.id)
            .ok_or(RuntimeError::InvalidOutput)?;
        proof
            .validate()
            .map_err(super::super::proof_state::classify)?;
        let candidate = linux_evidence_candidate(&control, file_entry_id)
            .map_err(analysis_error)?
            .ok_or_else(missing_file_range)?;
        let (value, records) = analyze_candidate(context, source, &mut reader, &candidate)?;
        rows += records;
        writer.push(value)?;
    }
    let manifest = writer.finish()?;
    let count = page.candidates.entries.len() as u64;
    if page.candidates.next_cursor.is_none() && page.previous_candidates + count == 0 {
        return Err(missing_file_range());
    }
    super::source::validate(context, source)?;
    context.check_active()?;
    let output = json!({
        "analysis": "guest-linux",
        "sourceRevision": source,
        "platform": "linux",
        "candidateCount": count,
        "recordCount": rows,
        "candidatePages": manifest,
        "inputOrdinal": page.ordinal,
        "inputCursor": page.input_cursor,
        "nextCursor": page.candidates.next_cursor,
        "sourceComplete": page.candidates.next_cursor.is_none(),
        "diagnostics": [],
    });
    check_bytes(
        serialized_bytes(&output)?,
        context.request.resource_policy.page_bytes,
    )?;
    Ok(output)
}

fn open_linux_control(
    context: &ExecutionContext<'_>,
    source_id: &DataSourceId,
) -> Result<persistence_source::SourceReadSession, RuntimeError> {
    let storage = DataSourceRepo::new(&context.connection)
        .find_storage(source_id)
        .map_err(database_error)?
        .ok_or_else(missing_file_range)?;
    if DataSourcePlatform::parse_explicit(&storage.platform) != Ok(DataSourcePlatform::Linux) {
        return Err(RuntimeError::unsupported(CapabilityKind::FileRange));
    }
    if !matches!(storage.import_state.as_str(), "ready" | "ready_metadata") {
        return Err(RuntimeError::missing(EvidenceRequirement::NamespacePage));
    }
    persistence_source::control::open_registered_source_db_read_only(
        &context.connection,
        context.case_root,
        source_id,
    )
    .map_err(database_error)
}

fn analyze_candidate(
    context: &ExecutionContext<'_>,
    source: &SourceRevisionRef,
    reader: &mut SourceReadContext<'_>,
    candidate: &EvidenceCandidate,
) -> Result<(Value, u64), RuntimeError> {
    context.check_active()?;
    if candidate.data_source_id != source.source_id || candidate.category != "LinuxArtifacts" {
        return Err(RuntimeError::InvalidDefinition);
    }
    let entry = FileRepo::new(&reader.source_connection())
        .find_by_id(&candidate.file_id)
        .map_err(database_error)?
        .ok_or_else(missing_file_range)?;
    if entry.data_source_id.0 != source.source_id
        || entry.size != Some(candidate.size)
        || entry.path != candidate.path
    {
        return Err(RuntimeError::conflicted(ConflictReason::InputChanged));
    }
    if candidate.encrypted || entry.encrypted {
        return Err(RuntimeError::missing(
            EvidenceRequirement::DecryptionMaterial,
        ));
    }
    let bytes = read_candidate(context, reader, candidate)?;
    let digest = infrastructure::hashing::sha256_bytes(&bytes);
    if entry
        .hash_sha256
        .as_ref()
        .is_some_and(|expected| expected != &digest)
    {
        return Err(RuntimeError::corrupt(MetadataFailure::InvalidChecksum));
    }
    context.check_active()?;
    let outcome = extract_linux_candidate(candidate, &bytes);
    context.check_active()?;
    validate_outcome(candidate, &outcome)?;
    let rows = outcome
        .artifacts
        .len()
        .checked_add(outcome.timeline_events.len())
        .ok_or(RuntimeError::Capacity)? as u64;
    Ok((
        json!({
            "sourceId": candidate.data_source_id,
            "fileId": candidate.file_id.0,
            "path": candidate.path,
            "partitionIndex": candidate.partition_index,
            "size": bytes.len(),
            "sha256": digest,
            "contentIdentity": candidate.content_identity,
            "evidenceKind": candidate.evidence_kind,
            "parser": candidate.parser,
            "artifacts": outcome.artifacts,
            "events": outcome.timeline_events,
            "diagnosticCounts": outcome.diagnostic_counts,
            "diagnostics": [],
        }),
        rows,
    ))
}

fn read_candidate(
    context: &ExecutionContext<'_>,
    reader: &mut SourceReadContext<'_>,
    candidate: &EvidenceCandidate,
) -> Result<Vec<u8>, RuntimeError> {
    let limit = context
        .request
        .resource_policy
        .bytes
        .min(MAX_ANALYSIS_SOURCE_BYTES as u64);
    check_bytes(candidate.size, limit)?;
    if candidate.size == 0 {
        return Err(missing_file_range());
    }
    let capacity = usize::try_from(candidate.size).map_err(|_| RuntimeError::Capacity)?;
    let mut bytes = Vec::with_capacity(capacity);
    while (bytes.len() as u64) < candidate.size {
        context.check_active()?;
        let offset = bytes.len() as u64;
        let length = (candidate.size - offset)
            .min(infrastructure::constants::MAX_RANGE_LENGTH as u64) as u32;
        let page = read_file_bytes_for_case(&mut *reader, &candidate.file_id, offset, length)
            .map_err(file_error)?;
        if page.len() != length as usize {
            return Err(RuntimeError::corrupt(MetadataFailure::Truncated));
        }
        bytes.extend_from_slice(&page);
    }
    context.check_active()?;
    Ok(bytes)
}

fn validate_outcome(
    candidate: &EvidenceCandidate,
    outcome: &ExtractionOutcome,
) -> Result<(), RuntimeError> {
    let counts = outcome.diagnostic_counts;
    if counts.read_failures != 0 {
        return Err(RuntimeError::Target(TargetFailure::IoUnavailable));
    }
    if counts.corrupt_inputs != 0 {
        return Err(RuntimeError::corrupt(MetadataFailure::InvalidStructure));
    }
    if counts.capability_limits != 0 || counts.recovered_inputs != 0 || !outcome.warnings.is_empty()
    {
        return Err(RuntimeError::unsupported(CapabilityKind::FileRange));
    }
    if counts.empty_inputs != 0
        || outcome.artifacts.is_empty() && outcome.timeline_events.is_empty()
    {
        return Err(missing_file_range());
    }
    if outcome
        .artifacts
        .iter()
        .any(|artifact| artifact.source_object_id.as_ref() != Some(&candidate.file_id))
        || outcome
            .timeline_events
            .iter()
            .any(|event| event.source_object_id != candidate.file_id.0)
    {
        return Err(RuntimeError::InvalidOutput);
    }
    Ok(())
}

fn analysis_error(error: AnalysisServiceError) -> RuntimeError {
    match error {
        AnalysisServiceError::Db(error) => database_error(error),
        AnalysisServiceError::Io(error) => super::super::proof_state::classify(error),
        AnalysisServiceError::Cancelled => RuntimeError::cancelled(CancellationScope::Target),
        AnalysisServiceError::Unsupported(_) => {
            RuntimeError::unsupported(CapabilityKind::FileRange)
        }
        AnalysisServiceError::CorruptInput(_) | AnalysisServiceError::Extraction(_) => {
            RuntimeError::corrupt(MetadataFailure::InvalidStructure)
        }
        AnalysisServiceError::NotFound(_, _) => missing_file_range(),
        _ => RuntimeError::InvalidOutput,
    }
}

fn file_error(error: FileServiceError) -> RuntimeError {
    match error {
        FileServiceError::Db(error) => database_error(error),
        FileServiceError::Io(error) => super::super::proof_state::classify(error),
        FileServiceError::Integrity(_) => RuntimeError::corrupt(MetadataFailure::InvalidChecksum),
        FileServiceError::NotFound(_) => missing_file_range(),
        FileServiceError::Unsupported(_) => RuntimeError::unsupported(CapabilityKind::FileRange),
        _ => RuntimeError::InvalidOutput,
    }
}

fn missing_file_range() -> RuntimeError {
    RuntimeError::missing_capability(CapabilityKind::FileRange)
}
