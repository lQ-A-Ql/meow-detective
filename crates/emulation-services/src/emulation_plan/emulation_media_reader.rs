use super::EmulationPlanError;
use domain::{CaseId, DataSource};
use evidence_core::EvidenceReader;
use std::path::Path;

pub(super) fn open_for_scope(
    conn: &impl persistence_sqlite::CaseReadAccess,
    root: &Path,
    case: &CaseId,
    source: &DataSource,
    scope: &source_kernel::source_runtime::read_scope::SourceReadScope,
) -> Result<Box<dyn EvidenceReader>, EmulationPlanError> {
    Ok(evidence_access::source_runtime::media::open_for_scope(
        conn, root, case, source, scope,
    )?)
}

pub(super) fn prepare_media_parent(
    conn: &impl persistence_sqlite::CaseReadAccess,
    root: &Path,
    case: &CaseId,
    source: &DataSource,
    scope: &source_kernel::source_runtime::read_scope::SourceReadScope,
) -> Result<super::PreparedEmulationParent, EmulationPlanError> {
    let reader = open_for_scope(conn, root, case, source, scope)?;
    let length = reader.info().size;
    let digest = hex::decode(scope.fingerprint())
        .map_err(|error| EmulationPlanError::Catalog(error.to_string()))?;
    let digest: [u8; 32] = digest
        .try_into()
        .map_err(|_| EmulationPlanError::Catalog("invalid media identity".into()))?;
    Ok(super::PreparedEmulationParent {
        provider: std::sync::Arc::new(evidence_block::EvidenceReaderBlockProvider::new(reader)),
        identity: evidence_emulation::ParentIdentity::new(length, digest)?,
        source_volume: None,
        derived_ntfs: None,
    })
}

#[cfg(test)]
#[path = "../../tests/unit/emulation_plan/emulation_media_reader.rs"]
mod tests;
