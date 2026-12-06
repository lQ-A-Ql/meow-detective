use app_services::import::{ImportRequest, ImportSettings, ImportSourceKind};
use domain::DataSourcePlatform;
use transport::{
    commands::{
        AppSettingsDto, ImportDataSourceRequest, ImportSourceKindDto, ImportTargetPlatformDto,
    },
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

pub(super) fn load_import_settings(path: &std::path::Path) -> AppSettingsDto {
    match std::fs::read_to_string(path) {
        Ok(raw) => match serde_json::from_str::<AppSettingsDto>(&raw) {
            Ok(settings) => {
                if let Err(error) = settings.validate() {
                    tracing::warn!(
                        "Ignoring invalid app settings at {}: {}",
                        path.display(),
                        error
                    );
                    AppSettingsDto::default()
                } else {
                    settings
                }
            }
            Err(error) => {
                tracing::warn!(
                    "Ignoring unreadable app settings at {}: {}",
                    path.display(),
                    error
                );
                AppSettingsDto::default()
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => AppSettingsDto::default(),
        Err(error) => {
            tracing::warn!(
                "Ignoring app settings read error at {}: {}",
                path.display(),
                error
            );
            AppSettingsDto::default()
        }
    }
}

pub(super) fn import_analysis_mode_from_settings(
    value: &str,
) -> app_services::import::ImportAnalysisMode {
    match value {
        "budgetedContent" => app_services::import::ImportAnalysisMode::BudgetedContent,
        "fullContent" => app_services::import::ImportAnalysisMode::FullContent,
        _ => app_services::import::ImportAnalysisMode::MetadataOnly,
    }
}
