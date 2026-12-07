use domain::deleted_recovery::RecoveryHashAlgorithm;

use crate::{proto::meow::recovery::deleted::v1 as wire, CommandError};

fn source_id(value: &str) -> Result<(), CommandError> {
    if value.is_empty()
        || value.len() > 256
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    {
        return Err(CommandError::invalid_input("dataSourceId is invalid"));
    }
    Ok(())
}

fn recovery_id(value: &str) -> Result<(), CommandError> {
    let hash = value
        .strip_prefix("recovery:")
        .ok_or_else(|| CommandError::invalid_input("recoveryId is invalid"))?;
    if hash.len() != 64
        || !hash
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
    {
        return Err(CommandError::invalid_input("recoveryId is invalid"));
    }
    Ok(())
}

pub fn run_request(
    value: wire::RunDeletedRecoveryRequest,
) -> Result<wire::RunDeletedRecoveryRequest, CommandError> {
    source_id(&value.data_source_id)?;
    Ok(value)
}

pub fn list_request(
    value: wire::ListDeletedRecoveriesRequest,
) -> Result<wire::ListDeletedRecoveriesRequest, CommandError> {
    source_id(&value.data_source_id)?;
    if value.limit == 0 || value.limit > 500 {
        return Err(CommandError::invalid_input(
            "limit must be between 1 and 500",
        ));
    }
    Ok(value)
}

pub fn hash_request(
    mut value: wire::SearchDeletedRecoveriesByHashRequest,
) -> Result<
    (
        wire::SearchDeletedRecoveriesByHashRequest,
        RecoveryHashAlgorithm,
    ),
    CommandError,
> {
    source_id(&value.data_source_id)?;
    value.hash = value.hash.trim().to_ascii_lowercase();
    let algorithm = match value.hash.len() {
        32 => RecoveryHashAlgorithm::Md5,
        40 => RecoveryHashAlgorithm::Sha1,
        64 => RecoveryHashAlgorithm::Sha256,
        _ => return Err(CommandError::invalid_input("hash length is invalid")),
    };
    if !value
        .hash
        .bytes()
        .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
    {
        return Err(CommandError::invalid_input(
            "hash must contain only hexadecimal characters",
        ));
    }
    Ok((value, algorithm))
}

pub fn range_request(
    value: wire::ReadDeletedRecoveryRangeRequest,
) -> Result<wire::ReadDeletedRecoveryRangeRequest, CommandError> {
    source_id(&value.data_source_id)?;
    recovery_id(&value.recovery_id)?;
    if value.length == 0 || value.length > 1024 * 1024 {
        return Err(CommandError::invalid_input(
            "length must be between 1 and 1048576 bytes",
        ));
    }
    Ok(value)
}

pub fn export_request(
    value: wire::ExportDeletedRecoveryRequest,
) -> Result<wire::ExportDeletedRecoveryRequest, CommandError> {
    source_id(&value.data_source_id)?;
    recovery_id(&value.recovery_id)?;
    crate::commands::validate_export_destination_path(&value.destination_path)
        .map_err(CommandError::invalid_input)?;
    Ok(value)
}
