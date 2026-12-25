mod access;
mod configuration;
mod definition;
mod execution;
mod input;
mod operation;
mod preparation;

use std::path::Path;

use domain::bitlocker::BitLockerCatalogImport;

use super::{
    audit::{self, BitLockerAudit},
    BitLockerServiceError,
};

pub(crate) use access::BitLockerReaderPort;
pub(crate) use configuration::configure;
pub use preparation::{prepare_unlocked_bitlocker_catalog, PreparedBitLockerCatalog};

pub fn unlocked_bitlocker_catalog_response(
    connection: &mut persistence_sqlite::CaseWriteSession,
    case_root: &Path,
    prepared: PreparedBitLockerCatalog,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<BitLockerCatalogImport, BitLockerServiceError> {
    let result = import_core::catalog::published_bitlocker_catalog(
        connection,
        case_root,
        &prepared.identity,
        cancel,
    )?
    .ok_or(import_core::catalog::BitLockerCatalogError::Publication)?;
    let imported = prepared.previous_receipt.as_ref() != Some(&result.publication.batch_receipt);
    let identity = &prepared.identity;
    audit::record(
        connection,
        BitLockerAudit {
            case_id: &identity.capture.source.case_id,
            data_source_id: &identity.capture.source.source_id,
            partition_index: identity.partition_index,
            metadata_fingerprint: Some(&identity.metadata_fingerprint),
            operation: "catalogImport",
            outcome: if imported {
                "success"
            } else {
                "alreadyImported"
            },
            error_code: None,
            extra_details: Some(&serde_json::json!({
                "sourceRevision": identity.capture.source.revision,
                "generation": result.publication.generation,
                "publicationReceipt": result.publication.batch_receipt,
            })),
        },
    );
    Ok(BitLockerCatalogImport {
        volume: prepared.volume,
        imported,
        file_count: imported.then_some(result.counts.files),
        directory_count: imported.then_some(result.counts.directories),
        total_size: imported.then_some(result.counts.total_bytes),
        warnings: result.warnings,
    })
}

#[cfg(test)]
#[path = "../../tests/unit/bitlocker_catalog.rs"]
mod tests;
