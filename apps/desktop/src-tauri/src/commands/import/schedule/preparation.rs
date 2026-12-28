use app_services::import::{ImportRequest, ImportSettings, ImportSourceKind};
use domain::DataSourcePlatform;
use transport::{proto::meow::imports::v1 as wire, CommandError};

pub(super) fn import_request(
    request: wire::ImportDataSourceRequest,
    settings: ImportSettings,
) -> Result<ImportRequest, CommandError> {
    let platform = import_platform(request.platform)?;
    transport::imports::validate_request(&request)?;
    let source_kind = match wire::SourceKind::try_from(request.source_kind) {
        Ok(wire::SourceKind::Auto) => ImportSourceKind::Auto,
        Ok(wire::SourceKind::LinuxEvidenceSet) => ImportSourceKind::LinuxEvidenceSet,
        Ok(wire::SourceKind::LocalDisk) => ImportSourceKind::LocalDisk,
        _ => {
            return Err(CommandError::invalid_input(
                "import source kind is required",
            ))
        }
    };
    Ok(ImportRequest {
        client_request_key: request.client_request_key,
        source_path: request.source_path,
        source_kind,
        platform,
        profile: request.profile,
        settings,
    })
}

pub(super) fn import_platform(platform: i32) -> Result<DataSourcePlatform, CommandError> {
    match wire::TargetPlatform::try_from(platform) {
        Ok(wire::TargetPlatform::Windows) => Ok(DataSourcePlatform::Windows),
        Ok(wire::TargetPlatform::Linux) => Ok(DataSourcePlatform::Linux),
        #[cfg(feature = "android")]
        Ok(wire::TargetPlatform::Android) => Ok(DataSourcePlatform::Android),
        _ => Err(CommandError::unsupported(
            "unsupported data source platform",
        )),
    }
}
