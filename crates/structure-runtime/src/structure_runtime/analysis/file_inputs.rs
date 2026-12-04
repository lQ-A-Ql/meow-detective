use super::super::{frontier::CapabilityEntry, RuntimeError};
use domain::structure::{
    canonical_identity, ByteCoverage, ByteRange, CapabilityIntegrity, CapabilityKind,
    CapabilityRef, CoverageContext, SourceCaptureRef, TargetCoverage, TargetSelector,
};
use rusqlite::Connection;
use std::collections::BTreeSet;

pub(in crate::structure_runtime) fn page(
    connection: &Connection,
    case_root: &std::path::Path,
    request: &domain::structure::StructureRequest,
    cancel: &std::sync::atomic::AtomicBool,
    capture: &SourceCaptureRef,
    scope: &str,
    context: &CoverageContext,
    cursor: Option<&[u8]>,
) -> Result<super::super::analysis_pages::CandidatePage, RuntimeError> {
    let control = source_kernel::source_db::open_registered_source_db_read_only(
        connection,
        case_root,
        &domain::DataSourceId(capture.source.source_id.clone()),
    )?;
    let page = analysis_core::analysis_service::linux_evidence_candidate_page(
        &control,
        cursor,
        request
            .resource_policy
            .page_rows
            .min(request.resource_policy.active_work_items) as usize,
        request
            .resource_policy
            .page_bytes
            .min(persistence_sqlite::repositories::structure_run_repo::MAX_RECORD_BYTES as u64)
            / 4,
        cancel,
    )
    .map_err(|error| match error {
        analysis_core::analysis_service::AnalysisServiceError::Io(error) => {
            super::super::proof_state::classify(error)
        }
        error => RuntimeError::Io(std::io::Error::other(error)),
    })?;
    Ok(super::super::analysis_pages::CandidatePage {
        entries: page
            .candidates
            .into_iter()
            .map(|candidate| {
                let selector = selector(&candidate, context)?;
                Ok::<_, RuntimeError>(super::super::analysis_pages::CandidateInput {
                    entry: entry(candidate, capture, scope, context, &selector)?,
                    selector,
                })
            })
            .collect::<Result<Vec<_>, _>>()?,
        next_cursor: page.next_cursor,
        record_count: page.record_count as u64,
    })
}

fn entry(
    candidate: analysis_core::analysis_service::EvidenceCandidate,
    capture: &SourceCaptureRef,
    scope: &str,
    context: &CoverageContext,
    selector: &TargetSelector,
) -> Result<CapabilityEntry, RuntimeError> {
    let TargetSelector::File { range, .. } = selector else {
        return Err(RuntimeError::InvalidDefinition);
    };
    let ranges = range.into_iter().copied().collect::<Vec<_>>();
    Ok(CapabilityEntry {
        capability: CapabilityRef::new(
            selector
                .identity()
                .map_err(|_| RuntimeError::InvalidOutput)?,
            context.view_id.clone(),
            CapabilityKind::FileRange,
            capture.source.revision,
            CapabilityIntegrity::Observed,
            TargetCoverage::Bytes(ByteCoverage {
                target_size: candidate.size,
                requested: ranges.clone(),
                verified: vec![],
                native_holes: vec![],
                unknown: ranges,
                unreadable: vec![],
            }),
        )
        .map_err(|_| RuntimeError::InvalidOutput)?,
        scope_id: scope.into(),
        native_roles: BTreeSet::from([
            "guest-linux-artifacts".into(),
            format!("guest-linux-artifacts:{}", context.view_id),
            canonical_identity("registered-derived-capture-v1", capture)?,
        ]),
    })
}

fn selector(
    candidate: &analysis_core::analysis_service::EvidenceCandidate,
    context: &CoverageContext,
) -> Result<TargetSelector, RuntimeError> {
    Ok(TargetSelector::File {
        view_id: context.view_id.clone(),
        namespace_snapshot: context.version.native_value.clone(),
        file_entry_id: candidate.file_id.clone(),
        stream: None,
        range: (candidate.size != 0)
            .then(|| ByteRange::new(0, candidate.size))
            .transpose()
            .map_err(|_| RuntimeError::InvalidOutput)?,
    })
}
