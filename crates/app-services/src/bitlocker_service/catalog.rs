mod access;
mod configuration;
mod definition;
mod execution;
mod input;
mod operation;
mod preparation;

use std::{path::Path, sync::Arc};

use domain::bitlocker::BitLockerCatalogImport;
use structure_runtime::structure_runtime::{
    native_unlocked_catalog::UNLOCKED_CATALOG_ROLE, CapabilityEntry, ExecutableRegistry,
};

use super::{
    audit::{self, BitLockerAudit},
    BitLockerRuntimeContext, BitLockerServiceError,
};

pub(crate) use access::BitLockerReaderPort;
pub(crate) use configuration::configure;
pub use preparation::{prepare_unlocked_bitlocker_catalog, PreparedBitLockerCatalog};

pub fn register_unlocked_bitlocker_catalog(
    registry: &mut ExecutableRegistry,
    prepared: &PreparedBitLockerCatalog,
    runtimes: BitLockerRuntimeContext<'_>,
) -> Result<(), BitLockerServiceError> {
    prepared.identity.validate()?;
    let selection = prepared.identity.selection();
    configuration::register(
        registry,
        std::collections::BTreeMap::from([(
            domain::structure::canonical_identity("source-capture-v1", &selection.capture)
                .map_err(|_| {
                    structure_runtime::structure_runtime::RuntimeError::InvalidRegistration
                })?,
            selection,
        )]),
        BitLockerReaderPort::Registered {
            preview: Arc::clone(runtimes.preview_runtime),
            registry: Arc::clone(runtimes.bitlocker_runtime),
        },
    )?;
    Ok(())
}

pub fn unlocked_bitlocker_catalog_seed(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    prepared: &PreparedBitLockerCatalog,
    scope_id: &str,
) -> Result<CapabilityEntry, BitLockerServiceError> {
    prepared.identity.validate()?;
    let mut seed = structure_runtime::structure_runtime::native_catalog::published_source_seed(
        connection,
        &prepared.identity.capture,
        scope_id,
    )?;
    seed.native_roles = std::collections::BTreeSet::from([UNLOCKED_CATALOG_ROLE.into()]);
    Ok(seed)
}

pub fn unlocked_bitlocker_catalog_response(
    connection: &mut persistence_sqlite::CaseWriteSession,
    case_root: &Path,
    prepared: PreparedBitLockerCatalog,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<BitLockerCatalogImport, BitLockerServiceError> {
    let result = import_core::bitlocker_catalog_service::published_bitlocker_catalog(
        connection,
        case_root,
        &prepared.identity,
        cancel,
    )?
    .ok_or(import_core::bitlocker_catalog_service::BitLockerCatalogError::Publication)?;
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
