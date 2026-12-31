use super::{NativeProcessingError, NativeProcessingKind};

pub(super) fn selected(
    kind: NativeProcessingKind,
    platform: domain::DataSourcePlatform,
) -> Result<&'static [&'static str], NativeProcessingError> {
    match kind {
        NativeProcessingKind::Plugins => Ok(&["PluginArtifacts"]),
        NativeProcessingKind::Email => Ok(&["Email"]),
        NativeProcessingKind::Artifacts => artifact_extraction_categories(platform)
            .ok_or(NativeProcessingError::UnsupportedInput { kind }),
        _ => Ok(&[]),
    }
}

pub(super) fn artifact_extraction_categories(
    platform: domain::DataSourcePlatform,
) -> Option<&'static [&'static str]> {
    match platform {
        domain::DataSourcePlatform::Windows => Some(&[
            "Registry",
            "BrowserHistory",
            "Email",
            "EventLogs",
            "ProgramExecution",
            "UserActivity",
            "RecycleBin",
            "Thumbnails",
            "ResourceUsage",
            "PluginArtifacts",
        ]),
        domain::DataSourcePlatform::Linux => Some(&["LinuxArtifacts"]),
        domain::DataSourcePlatform::Android | domain::DataSourcePlatform::Unknown => None,
    }
}
