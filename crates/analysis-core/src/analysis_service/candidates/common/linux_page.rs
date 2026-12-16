use std::sync::atomic::AtomicBool;

use persistence_source::store::{CatalogRecordStore, FileEntryRecord, ScanDirection};
use persistence_source::SourceReadAccess;

use super::{AnalysisServiceError, CandidateDiscovery, EvidenceCandidate};

pub struct LinuxCandidatePage {
    pub candidates: Vec<EvidenceCandidate>,
    pub next_cursor: Option<Vec<u8>>,
    pub record_count: usize,
}

pub fn linux_evidence_candidate(
    connection: &(impl SourceReadAccess + ?Sized),
    file_id: &domain::FileEntryId,
) -> Result<Option<EvidenceCandidate>, AnalysisServiceError> {
    let store = persistence_source::runtime::open_store(connection)?.ok_or_else(|| {
        AnalysisServiceError::InvalidInput("source detail storage is missing".into())
    })?;
    let catalog = CatalogRecordStore::from_read_handle(&store);
    let owner = persistence_source::control::identity::source_id(connection)?
        .ok_or_else(|| AnalysisServiceError::InvalidInput("source identity is missing".into()))?;
    let Some(entry) = catalog
        .get(&catalog.read_snapshot(), &owner, &file_id.0)
        .map_err(|error| AnalysisServiceError::Other(error.to_string()))?
    else {
        return Ok(None);
    };
    let definitions = super::selected_evidence_category_defs(&["LinuxArtifacts"]);
    let mut probe = |_: &FileEntryRecord| Ok(None);
    let mut discovery = CandidateDiscovery::new(&definitions, &mut probe);
    discovery.visit_entry(entry, &AtomicBool::new(false))?;
    Ok(discovery
        .finish(&AtomicBool::new(false))?
        .candidates
        .remove("LinuxArtifacts")
        .unwrap_or_default()
        .pop())
}

pub fn linux_evidence_candidate_page(
    connection: &(impl SourceReadAccess + ?Sized),
    cursor: Option<&[u8]>,
    limit: usize,
    byte_limit: u64,
    cancel: &AtomicBool,
) -> Result<LinuxCandidatePage, AnalysisServiceError> {
    super::ensure_not_cancelled(cancel)?;
    let store = persistence_source::runtime::open_store(connection)?.ok_or_else(|| {
        AnalysisServiceError::InvalidInput("source detail storage is missing".into())
    })?;
    let catalog = CatalogRecordStore::from_read_handle(&store);
    let owner = persistence_source::control::identity::source_id(connection)?
        .ok_or_else(|| AnalysisServiceError::InvalidInput("source identity is missing".into()))?;
    let page = catalog
        .list_all_bounded(
            &catalog.read_snapshot(),
            &owner,
            cursor,
            ScanDirection::Forward,
            limit,
            byte_limit as usize,
        )
        .map_err(|error| match error {
            persistence_source::store::StorageError::ReadPageLimit { bytes, limit } => {
                AnalysisServiceError::Io(
                    source_kernel::resource_budget::ResourceError::Limit {
                        resource: domain::structure::ResourceKind::Bytes,
                        required: bytes as u64,
                        limit: limit as u64,
                    }
                    .into_io(),
                )
            }
            error => AnalysisServiceError::Other(error.to_string()),
        })?;
    let definitions = super::selected_evidence_category_defs(&["LinuxArtifacts"]);
    let mut probe = |_: &FileEntryRecord| Ok(None);
    let mut discovery = CandidateDiscovery::new(&definitions, &mut probe);
    let record_count = page.records.len();
    let next_cursor = page.next_cursor;
    for entry in page.records {
        discovery.visit_entry(entry, cancel)?;
    }
    let mut result = discovery.finish(cancel)?;
    let candidates = result
        .candidates
        .remove("LinuxArtifacts")
        .unwrap_or_default();
    Ok(LinuxCandidatePage {
        candidates,
        next_cursor,
        record_count,
    })
}
