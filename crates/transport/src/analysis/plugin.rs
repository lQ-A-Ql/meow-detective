use super::{model, wire, CommandError};

message!(PluginModuleDto => PluginModule {
    result: receipt,
    plugin_id: direct, display_name: direct, plugin_version: direct, evidence_platform: direct,
    families: list, total_count: direct, warnings: direct,
});
message!(PluginFamilyCountDto => PluginFamilyCount { family: direct, count: direct });
message!(PluginFamilyEntriesDto => PluginFamilyEntries {
    result: receipt,
    plugin_id: direct, family: direct, total_count: direct, truncated: direct, entries: list,
});
message!(PluginArtifactEntryDto => PluginArtifactEntry {
    identity: optional,
    artifact_id: direct, file_id: direct, source_path: direct, title: direct,
    summary: direct, confidence: direct, attrs: attrs, created_at: time,
});
collection!(PluginModuleDto => PluginModules);
