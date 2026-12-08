use std::collections::BTreeSet;

use analysis_plugins::plugin_loader::{PluginLoadReport, PluginModuleMeta};
use domain::DataSourcePlatform;

pub(super) fn plugin_policy_identity(
    platform: DataSourcePlatform,
    report: &PluginLoadReport,
) -> String {
    policy_for_modules(
        report
            .plugins
            .iter()
            .map(|plugin| plugin.module_meta())
            .filter(|module| module.evidence_platform == platform.as_storage_str()),
    )
}

pub(super) fn policy_for_modules(modules: impl IntoIterator<Item = PluginModuleMeta>) -> String {
    let modules = modules
        .into_iter()
        .map(|module| {
            (
                module.plugin_id,
                module.plugin_version,
                module.evidence_platform,
                module.families.into_iter().collect::<BTreeSet<_>>(),
            )
        })
        .collect::<BTreeSet<_>>();
    domain::structure::canonical_identity_digest(
        "plugin-analysis-policy-v1",
        &(
            super::analysis_extraction_policy_identity(),
            ["PluginArtifacts"],
            modules,
        ),
    )
    .expect("plugin policy contains validated module identities")
}
