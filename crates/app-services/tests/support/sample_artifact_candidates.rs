#![allow(dead_code)]

use analysis_core::analysis_service::{EvidenceCandidate, ExtractionOutcome};
use domain::{DataSourceId, FileEntry};
use persistence_source::repositories::FileRepo;
use persistence_sqlite::{DbError, DbResult};

pub fn candidate(
    connection: &(impl persistence_source::SourceReadAccess + ?Sized),
    source: &DataSourceId,
    partition: usize,
    path: &str,
    category: &str,
    parser: &str,
    bytes: &[u8],
) -> DbResult<EvidenceCandidate> {
    let entry = entry(connection, source, partition, path)?;
    Ok(from_entry(&entry, category, parser, bytes))
}

pub fn entry(
    connection: &(impl persistence_source::SourceReadAccess + ?Sized),
    source: &DataSourceId,
    partition: usize,
    path: &str,
) -> DbResult<FileEntry> {
    FileRepo::new(connection)
        .find_by_partition_and_path(source, partition, path)?
        .ok_or_else(|| DbError::System(format!("Catalog file is missing: {path}")))
}

pub fn from_entry(
    entry: &FileEntry,
    category: &str,
    parser: &str,
    bytes: &[u8],
) -> EvidenceCandidate {
    let size = entry
        .size
        .expect("Catalog evidence file has a recorded size");
    EvidenceCandidate {
        file_id: entry.id.clone(),
        data_source_id: entry.data_source_id.0.clone(),
        partition_index: None,
        path: entry.path.clone(),
        size,
        catalog_confirms_empty: size == 0,
        encrypted: entry.encrypted,
        content_identity: infrastructure::hashing::sha256_bytes(bytes),
        companions: Vec::new(),
        modified_at: entry.modified_at,
        evidence_kind: parser.into(),
        parser: parser.into(),
        category: category.into(),
    }
}

pub fn append(outcome: ExtractionOutcome, sink: &mut artifacts_core::VecSink) {
    for warning in &outcome.warnings {
        eprintln!("{warning}");
    }
    sink.artifacts.extend(outcome.artifacts);
    sink.timeline_events.extend(outcome.timeline_events);
}
