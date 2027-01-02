//! Immutable native assertion records held for the lifetime of their case.
mod history;
mod merkle;
mod preparation;
mod reader;
mod scan;
mod writer;

use persistence_fjall::{encode_key, KeyPart, SourceStore};
use persistence_sqlite::repositories::{
    install_lineage_archive_reader, LineageArchiveIndex as Index,
    LineageArchiveRecord as NativeRecord, LineageRepoError as Error, LineageRepoResult as Result,
};
pub use reader::{inclusion_proof, InclusionProof};
use std::{path::Path, sync::Arc};
pub use writer::ArchiveWriter;

pub(crate) const DIRECTORY_NAME: &str = "lineage.fjall";

pub(in crate::lineage_archive) fn check_cancel(
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<()> {
    if cancel.load(std::sync::atomic::Ordering::Acquire) {
        Err(Error::Database(persistence_sqlite::DbError::ReadCancelled))
    } else {
        Ok(())
    }
}

pub fn install_reader() {
    install_lineage_archive_reader(reader::open);
}

fn open_store(root: &Path, create: bool) -> Result<Arc<SourceStore>> {
    let root = root
        .canonicalize()
        .map_err(|_| Error::NotFound("case directory"))?;
    let dir = root.join(DIRECTORY_NAME);
    if create
        && !dir
            .try_exists()
            .map_err(|_| Error::Invalid("archive path"))?
    {
        std::fs::create_dir(&dir)
            .or_else(|e| {
                if e.kind() == std::io::ErrorKind::AlreadyExists {
                    Ok(())
                } else {
                    Err(e)
                }
            })
            .map_err(|_| Error::Invalid("create archive directory"))?;
    }
    let path = dir
        .canonicalize()
        .map_err(|_| Error::NotFound("case lineage archive"))?;
    if path.parent() != Some(root.as_path())
        || path != dir
        || !path.is_dir()
        || (!create && !path.join("version").is_file())
    {
        return Err(Error::Binding("case archive directory"));
    }
    crate::runtime::open_source_store_at_path(path).map_err(runtime_storage_error)
}

fn storage_error(error: persistence_fjall::FjallStorageError) -> Error {
    tracing::error!(%error,"case lineage archive operation failed");
    Error::Database(persistence_sqlite::DbError::System(
        "case lineage archive operation failed".into(),
    ))
}

fn runtime_storage_error(error: crate::runtime::StorageRuntimeError) -> Error {
    tracing::error!(%error,"case lineage archive runtime operation failed");
    Error::Database(persistence_sqlite::DbError::System(
        "case lineage archive runtime operation failed".into(),
    ))
}

fn record_key(scope: &str, ordinal: u64) -> Result<Vec<u8>> {
    encode_key(
        "lineage.record.v1",
        &[KeyPart::Text(scope.into()), KeyPart::U64(ordinal)],
    )
    .map_err(storage_error)
}

fn node_key(scope: &str, level: u16, position: u64) -> Result<Vec<u8>> {
    encode_key(
        "lineage.merkle.v1",
        &[
            KeyPart::Text(scope.into()),
            KeyPart::U16(level),
            KeyPart::U64(position),
        ],
    )
    .map_err(storage_error)
}

fn family(index: Index) -> &'static str {
    match index {
        Index::Version => "lineage.version.v1",
        Index::Head => "lineage.head.v1",
        Index::Reference => "lineage.reference.v1",
        Index::Execution => "lineage.execution.v1",
        Index::ByAssertion => "lineage.by-assertion.v1",
        Index::ByInput => "lineage.by-input.v1",
        Index::BySubject => "lineage.by-subject.v1",
        Index::AnalysisObject => "lineage.analysis-object.v1",
    }
}

fn index_key(scope: &str, index: Index, id: &str, ordinal: Option<u64>) -> Result<Vec<u8>> {
    let mut parts = vec![KeyPart::Text(scope.into()), KeyPart::Text(id.into())];
    if let Some(ordinal) = ordinal {
        parts.push(KeyPart::U64(ordinal));
    }
    encode_key(family(index), &parts).map_err(storage_error)
}

pub(in crate::lineage_archive) fn matches_index(
    record: &NativeRecord,
    index: Index,
    id: &str,
) -> Result<bool> {
    use domain::evidence_lineage::EvidenceKind;
    match index {
        Index::Version => Ok(record.version.identity().version_id() == id),
        Index::Head => Ok(record.version.identity().logical_key() == id),
        Index::Execution => Ok(record.execution.id() == id),
        Index::ByAssertion => Ok(record.execution.subject().canonical_id()? == id),
        Index::BySubject => Ok(record.version.definition().subject.canonical_id()? == id),
        Index::Reference => {
            for reference in record.references() {
                if reference.canonical_id()? == id {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        Index::ByInput => {
            for input in &record.version.definition().fixed_inputs {
                if input.canonical_id()? == id {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        Index::AnalysisObject => {
            let subject = &record.version.definition().subject;
            if matches!(
                subject.kind(),
                EvidenceKind::Artifact | EvidenceKind::Timeline
            ) {
                Ok(subject
                    .local_id()
                    .ok_or(Error::Binding("analysis object"))?
                    == id)
            } else {
                Ok(false)
            }
        }
    }
}

pub(in crate::lineage_archive) fn visit_indexes(
    record: &NativeRecord,
    mut visit: impl FnMut(Index, &str) -> Result<()>,
) -> Result<()> {
    let identity = record.version.identity();
    let def = record.version.definition();
    visit(Index::Version, identity.version_id())?;
    visit(Index::Head, identity.logical_key())?;
    visit(Index::Execution, record.execution.id())?;
    visit(
        Index::ByAssertion,
        record.execution.subject().canonical_id_str(),
    )?;
    visit(Index::BySubject, def.subject.canonical_id_str())?;
    for reference in record.references() {
        visit(Index::Reference, reference.canonical_id_str())?;
    }
    for input in &def.fixed_inputs {
        visit(Index::ByInput, input.canonical_id_str())?;
    }
    use domain::evidence_lineage::EvidenceKind;
    if matches!(
        def.subject.kind(),
        EvidenceKind::Artifact | EvidenceKind::Timeline
    ) {
        let local = def
            .subject
            .local_id()
            .ok_or(Error::Binding("analysis object"))?;
        visit(Index::AnalysisObject, local)?;
    }
    Ok(())
}
