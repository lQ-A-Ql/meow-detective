pub fn artifact_extraction_categories(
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
