use domain::bitlocker::{BitLockerCatalogImport, BitLockerVolumeStatus};
use prost::Message;

use crate::{proto::meow::bitlocker::v1 as wire, CommandError};
pub mod dictionary;

pub fn source_revision(
    value: Option<crate::proto::meow::common::v1::SourceRevisionRef>,
) -> Result<domain::structure::SourceRevisionRef, CommandError> {
    let value = value.ok_or_else(|| CommandError::invalid_input("sourceRevision is required"))?;
    if value.case_id.trim().is_empty() || value.source_id.trim().is_empty() || value.revision == 0 {
        return Err(CommandError::invalid_input("sourceRevision is incomplete"));
    }
    Ok(domain::structure::SourceRevisionRef {
        case_id: value.case_id,
        source_id: value.source_id,
        revision: value.revision,
    })
}

pub fn target(
    value: wire::VolumeRequest,
) -> Result<domain::bitlocker::BitLockerVolumeTarget, CommandError> {
    Ok(domain::bitlocker::BitLockerVolumeTarget {
        source_revision: source_revision(value.source_revision)?,
        partition_index: value.partition_index,
    })
}

fn volume(value: BitLockerVolumeStatus) -> Result<wire::VolumeStatus, CommandError> {
    Ok(wire::VolumeStatus {
        binding: Some(
            crate::binding::to_proto(&value.binding)
                .map_err(|error| CommandError::internal(error.to_string()))?,
        ),
        data_source_id: value.data_source_id,
        partition_index: value.partition_index,
        unlocked: value.unlocked,
        encryption_method: value.encryption_method,
        encryption_method_code: value.encryption_method_code.into(),
        decryptable: value.decryptable,
        bytes_per_sector: value.bytes_per_sector.into(),
        metadata_fingerprint: value.metadata_fingerprint,
        metadata_copy_count: value.metadata_copy_count,
        protectors: value
            .protectors
            .into_iter()
            .map(|value| wire::Protector {
                code: value.code.into(),
                kind: value.kind,
                label: value.label,
                unlockable: value.unlockable,
            })
            .collect(),
        supports_password: value.supports_password,
        supports_recovery_password: value.supports_recovery_password,
        stored_key_available: value.stored_key_available,
        plaintext_filesystem: value.plaintext_filesystem,
        recovery_password_reconstruction: value.recovery_password_reconstruction.map(|value| {
            wire::RecoveryPasswordReconstruction {
                status: value.status,
                password: value.password,
                volume_guid: value.volume_guid,
                protector_guid: value.protector_guid,
                reverse_datum_fingerprint: value.reverse_datum_fingerprint,
                reason: value.reason,
            }
        }),
    })
}

pub fn volume_response(result: Result<BitLockerVolumeStatus, CommandError>) -> Vec<u8> {
    use wire::volume_response::Result;
    wire::VolumeResponse {
        result: Some(match result.and_then(volume) {
            Ok(value) => Result::Value(Box::new(value)),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn catalog_response(result: Result<BitLockerCatalogImport, CommandError>) -> Vec<u8> {
    use wire::catalog_import_response::Result;
    let result = result.and_then(|value| {
        Ok(wire::CatalogImport {
            volume: Some(volume(value.volume)?),
            imported: value.imported,
            file_count: value.file_count,
            directory_count: value.directory_count,
            total_size: value.total_size,
            warnings: value.warnings,
        })
    });
    wire::CatalogImportResponse {
        result: Some(match result {
            Ok(value) => Result::Value(Box::new(value)),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}
