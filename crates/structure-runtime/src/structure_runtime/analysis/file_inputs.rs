use std::{collections::BTreeSet, path::Path};

use domain::structure::{
    canonical_identity, ByteCoverage, ByteRange, CapabilityIntegrity, CapabilityKind,
    CapabilityRef, CoverageContext, SourceCaptureRef, TargetCoverage, TargetSelector,
};
use rusqlite::Connection;

use super::super::{frontier::CapabilityEntry, RuntimeError};

pub(super) fn seeds(
    connection: &Connection,
    root: &Path,
    capture: &SourceCaptureRef,
    scope: &str,
    context: &CoverageContext,
) -> Result<Vec<CapabilityEntry>, RuntimeError> {
    let control = source_kernel::source_db::open_registered_source_db_read_only(
        connection,
        root,
        &domain::DataSourceId(capture.source.source_id.clone()),
    )?;
    let candidates = analysis_core::analysis_service::evidence_candidates_for_categories(
        &control,
        &["LinuxArtifacts"],
    )
    .map_err(|error| RuntimeError::Io(std::io::Error::other(error)))?;
    candidates
        .into_iter()
        .map(|candidate| {
            let ranges = if candidate.size == 0 {
                vec![]
            } else {
                vec![ByteRange::new(0, candidate.size).map_err(|_| RuntimeError::InvalidOutput)?]
            };
            let selector = TargetSelector::File {
                view_id: context.view_id.clone(),
                namespace_snapshot: context.version.native_value.clone(),
                file_entry_id: candidate.file_id,
                stream: None,
                range: ranges.first().copied(),
            };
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
        })
        .collect()
}
