use app_services::import::{ImportRequest, ImportSettings, ImportSourceKind};
use domain::DataSourcePlatform;
use transport::{
    commands::{ImportDataSourceRequest, ImportSourceKindDto, ImportTargetPlatformDto},
    CommandError,
};

pub(super) fn import_request(
    request: ImportDataSourceRequest,
    settings: ImportSettings,
) -> Result<ImportRequest, CommandError> {
    let platform = import_platform_from_dto(request.platform)?;
    request.validate().map_err(CommandError::invalid_input)?;
    let source_kind = match request.source_kind {
        ImportSourceKindDto::Auto => ImportSourceKind::Auto,
        ImportSourceKindDto::LinuxEvidenceSet => ImportSourceKind::LinuxEvidenceSet,
        ImportSourceKindDto::LocalDisk => ImportSourceKind::LocalDisk,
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

pub(super) fn import_platform_from_dto(
    platform: ImportTargetPlatformDto,
) -> Result<DataSourcePlatform, CommandError> {
    match platform {
        ImportTargetPlatformDto::Windows => Ok(DataSourcePlatform::Windows),
        ImportTargetPlatformDto::Linux => Ok(DataSourcePlatform::Linux),
        ImportTargetPlatformDto::Android => Ok(DataSourcePlatform::Android),
        ImportTargetPlatformDto::Unsupported => Err(CommandError::unsupported(
            "unsupported data source platform",
        )),
    }
}
