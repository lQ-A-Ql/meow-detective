use super::MountServiceError;
use domain::{structure::SourceRevisionRef, CaseId, DataSource, DataSourceKind};
use evidence_core::{EvidenceReader, EvidenceReaderFactory};
use std::path::Path;

pub(super) fn open(
    conn: &rusqlite::Connection,
    root: &Path,
    case: &CaseId,
    source: &DataSource,
    reference: &SourceRevisionRef,
) -> Result<Box<dyn EvidenceReader>, MountServiceError> {
    let scope = super::emulation_media::media_source_scope(conn, root, reference)?;
    open_for_scope(conn, root, case, source, &scope)
}

pub(super) fn open_for_scope(
    conn: &rusqlite::Connection,
    root: &Path,
    case: &CaseId,
    source: &DataSource,
    scope: &source_kernel::source_runtime::read_scope::SourceReadScope,
) -> Result<Box<dyn EvidenceReader>, MountServiceError> {
    scope.validate_full()?;
    let reader = match source.kind {
        DataSourceKind::CephRbd => {
            ceph_reconstruction::ceph_reconstruction::open_derived_rbd_reader(
                conn, root, case, &source.id,
            )
            .map_err(|error| MountServiceError::Reader(error.to_string()))?
        }
        DataSourceKind::NestedRange => {
            evidence_access::source_runtime::nested_range::NestedRangeFactory::for_source(
                conn, root, case, &source.id,
            )?
            .open_reader()?
        }
        _ => evidence_access::datasource_service::open_evidence_reader(
            &source.source_path,
            &source.kind,
        )?,
    };
    Ok(scope.wrap(reader)?)
}

pub(super) fn prepare_media_parent(
    conn: &rusqlite::Connection,
    root: &Path,
    case: &CaseId,
    source: &DataSource,
    reference: &SourceRevisionRef,
) -> Result<super::PreparedEmulationParent, MountServiceError> {
    let reader = open(conn, root, case, source, reference)?;
    let length = reader.info().size;
    let identity = domain::structure::canonical_identity_digest("emulation-media-v1", reference)
        .map_err(|error| MountServiceError::Catalog(error.to_string()))?;
    let digest =
        hex::decode(identity).map_err(|error| MountServiceError::Catalog(error.to_string()))?;
    let digest: [u8; 32] = digest
        .try_into()
        .map_err(|_| MountServiceError::Catalog("invalid media identity".into()))?;
    Ok(super::PreparedEmulationParent {
        provider: std::sync::Arc::new(evidence_block::EvidenceReaderBlockProvider::new(reader)),
        identity: evidence_emulation::ParentIdentity::new(length, digest)?,
        source_volume: None,
        derived_ntfs: None,
    })
}
