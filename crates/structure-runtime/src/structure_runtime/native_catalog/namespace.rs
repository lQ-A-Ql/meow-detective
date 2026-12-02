use std::{path::Path, sync::atomic::AtomicBool};

use domain::structure::NamespacePage;
use import_core::native_catalog_service::CatalogBuildResult;
use persistence_source::analysis_results::{read_analysis_result, AnalysisResultRef};
use source_kernel::source_runtime::namespace_snapshot::NamespaceSnapshotPage;

use super::{
    super::{
        NamespaceRun, NamespaceRunError, NamespaceRunReport, NamespaceRunRequest, RuntimeError,
    },
    validate_result,
};

/// A committed native page. The checkpoint retains the durable traversal position.
#[derive(Debug, Clone)]
pub struct CatalogNamespaceReport {
    pub traversal: NamespaceRunReport,
    pub page: Option<NamespaceSnapshotPage>,
    pub coverage: Option<NamespacePage>,
    pub storage: Option<AnalysisResultRef>,
}

pub fn open_catalog_namespace_run(
    connection: &rusqlite::Connection,
    root: &Path,
    result: &CatalogBuildResult,
    mut request: NamespaceRunRequest,
    cancel: &AtomicBool,
) -> Result<NamespaceRun, RuntimeError> {
    validate_result(result, connection, root, cancel)?;
    let locator = result
        .namespace
        .as_ref()
        .ok_or(RuntimeError::InvalidDefinition)?;
    if request.source != result.capture.source {
        return Err(RuntimeError::InvalidDefinition);
    }
    if request.root_id.as_deref() == Some(super::capability::namespace_root(result)?.as_str()) {
        request.root_id = None;
    }
    let run = NamespaceRun::open(connection, root, request).map_err(namespace_error)?;
    if run.report().checkpoint.snapshot_id != locator.snapshot_id {
        return Err(RuntimeError::InvalidOutput);
    }
    Ok(run)
}

/// Advances one page using the existing reader, checkpoint and publication use case.
pub fn run_catalog_namespace(
    run: &mut NamespaceRun,
    connection: &rusqlite::Connection,
    root: &Path,
    source: &domain::structure::SourceRevisionRef,
    cancel: &AtomicBool,
) -> Result<CatalogNamespaceReport, RuntimeError> {
    let previous = run.report().checkpoint;
    if previous.case_id != source.case_id {
        return Err(RuntimeError::InvalidDefinition);
    }
    let advanced = run
        .advance(connection, root, cancel)
        .map_err(namespace_error)?;
    let traversal = run.report();
    if !advanced {
        return Ok(CatalogNamespaceReport {
            traversal,
            page: None,
            coverage: None,
            storage: None,
        });
    }
    let reference = traversal
        .last_output
        .as_ref()
        .ok_or(RuntimeError::InvalidOutput)?;
    let stored = read_analysis_result(root, source, &reference.receipt_id)?;
    let page: NamespaceSnapshotPage = serde_json::from_value(stored.output["page"].clone())
        .map_err(|_| RuntimeError::InvalidOutput)?;
    if stored.reference != *reference
        || stored.receipt.target_id != traversal.checkpoint.target_id
        || page.snapshot_id != previous.snapshot_id
        || page.query_sha256 != previous.query_sha256
        || page.first_ordinal != previous.next_ordinal
        || page.next_cursor != traversal.checkpoint.next_cursor
        || traversal.checkpoint.last_page_sha256.as_ref() != Some(&page.page_sha256)
    {
        return Err(RuntimeError::InvalidOutput);
    }
    let coverage = super::namespace_result::coverage_page(&page, previous.next_cursor)?;
    Ok(CatalogNamespaceReport {
        storage: Some(stored.reference),
        traversal,
        page: Some(page),
        coverage: Some(coverage),
    })
}

pub(super) fn namespace_error(error: NamespaceRunError) -> RuntimeError {
    match error {
        NamespaceRunError::LostOwner => RuntimeError::LostOwner,
        NamespaceRunError::Database(error) => RuntimeError::Database(error),
        NamespaceRunError::Storage(error) => RuntimeError::AnalysisStorage(error),
        NamespaceRunError::Io(error) => super::super::proof_state::classify(error),
        NamespaceRunError::Namespace(error) => snapshot_error(error),
        NamespaceRunError::OutputBytes { .. } => RuntimeError::Capacity,
        NamespaceRunError::File(super::super::namespace_file_verifier::NamespaceFileVerificationError::UnsupportedSource) => {
            RuntimeError::Target(domain::structure::TargetFailure::UnsupportedFeature {
                capability: domain::structure::CapabilityKind::FileRange,
            })
        }
        error => RuntimeError::Io(std::io::Error::other(error)),
    }
}

pub(super) fn snapshot_error(
    error: source_kernel::source_runtime::namespace_snapshot::NamespaceSnapshotError,
) -> RuntimeError {
    use source_kernel::source_runtime::namespace_snapshot::NamespaceSnapshotError;
    match error {
        NamespaceSnapshotError::Scope(error) | NamespaceSnapshotError::CheckpointIo(error) => {
            super::super::proof_state::classify(error)
        }
        NamespaceSnapshotError::Database(error) => RuntimeError::Database(error),
        NamespaceSnapshotError::SourceInvalidated => {
            RuntimeError::Target(domain::structure::TargetFailure::Conflicted {
                reason: domain::structure::ConflictReason::InputChanged,
            })
        }
        NamespaceSnapshotError::Unsupported(_) => {
            RuntimeError::Target(domain::structure::TargetFailure::UnsupportedFeature {
                capability: domain::structure::CapabilityKind::Namespace,
            })
        }
        NamespaceSnapshotError::PageBytes { .. } | NamespaceSnapshotError::PageRows { .. } => {
            RuntimeError::Capacity
        }
        error => RuntimeError::Io(std::io::Error::other(error)),
    }
}
