use crate::{proto::meow::imports::v1 as wire, CommandError};
use prost::Message;

pub fn validate_request(value: &wire::ImportDataSourceRequest) -> Result<(), CommandError> {
    if value.case_id.trim().is_empty() {
        return Err(CommandError::invalid_input("caseId is required"));
    }
    let key = value.client_request_key.trim();
    if key.is_empty() || key.len() > 512 || key.chars().any(char::is_control) {
        return Err(CommandError::invalid_input("client request key is invalid"));
    }
    let kind = wire::SourceKind::try_from(value.source_kind)
        .map_err(|_| CommandError::invalid_input("invalid import source kind"))?;
    let platform = wire::TargetPlatform::try_from(value.platform)
        .ok()
        .filter(|platform| *platform != wire::TargetPlatform::Unspecified)
        .ok_or_else(|| CommandError::unsupported("unsupported data source platform"))?;
    if kind == wire::SourceKind::LinuxEvidenceSet && platform != wire::TargetPlatform::Linux {
        return Err(CommandError::invalid_input(
            "linuxEvidenceSet imports must use platform linux",
        ));
    }
    if kind == wire::SourceKind::LocalDisk && platform != wire::TargetPlatform::Windows {
        return Err(CommandError::invalid_input(
            "localDisk imports must use platform windows",
        ));
    }
    let path_result = match kind {
        wire::SourceKind::LocalDisk => {
            crate::commands::validate_local_disk_source_path(&value.source_path)
        }
        wire::SourceKind::Auto | wire::SourceKind::LinuxEvidenceSet => {
            crate::commands::validate_import_source_path(&value.source_path)
        }
        wire::SourceKind::Unspecified => {
            return Err(CommandError::invalid_input(
                "import source kind is required",
            ))
        }
    };
    path_result.map_err(CommandError::invalid_input)?;
    if value
        .profile
        .as_ref()
        .is_some_and(|profile| profile.trim().is_empty() || profile.contains('\0'))
    {
        return Err(CommandError::invalid_input("import profile is invalid"));
    }
    Ok(())
}

pub fn import_response(result: Result<domain::import::ImportAcceptance, CommandError>) -> Vec<u8> {
    use wire::import_data_source_response::Result;
    let response = match result {
        Ok(value) => wire::ImportDataSourceResponse {
            result: Some(Result::Value(crate::structure_runs::run_reference(
                value.reference,
            ))),
            job_id: value.job_id.0,
            preparation_failure: value.preparation_failure.map(|failure| {
                wire::ImportPreparationFailure {
                    code: failure.code.as_str().into(),
                    message: failure.message().into(),
                    retryable: failure.retryable(),
                }
            }),
        },
        Err(error) => wire::ImportDataSourceResponse {
            result: Some(Result::Error(crate::rpc::error(error))),
            job_id: String::new(),
            preparation_failure: None,
        },
    };
    response.encode_to_vec()
}

pub fn cancel_response(result: Result<bool, CommandError>) -> Vec<u8> {
    use wire::cancel_import_response::Result;
    wire::CancelImportResponse {
        result: Some(match result {
            Ok(requested) => Result::Value(wire::CancelImportResult { requested }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn local_disks_response(result: Result<Vec<(u32, String, u64)>, CommandError>) -> Vec<u8> {
    use wire::list_local_disks_response::Result;
    wire::ListLocalDisksResponse {
        result: Some(match result {
            Ok(items) => Result::Value(wire::LocalDisks {
                items: items
                    .into_iter()
                    .map(|(disk_number, path, size)| wire::LocalDisk {
                        disk_number,
                        path,
                        size,
                    })
                    .collect(),
            }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}
