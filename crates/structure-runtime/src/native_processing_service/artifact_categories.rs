use std::collections::BTreeSet;

use super::{NativeProcessingError, NativeProcessingKind};

pub(super) fn coverage(
    kind: NativeProcessingKind,
    platform: domain::DataSourcePlatform,
    baseline: Option<&analysis_core::analysis_service::AnalysisBaseline>,
    counts: &super::NativeProcessingCounts,
) -> Result<(BTreeSet<String>, BTreeSet<String>), NativeProcessingError> {
    let selected = selected(kind, platform)?
        .iter()
        .map(|category| (*category).to_owned())
        .collect::<BTreeSet<_>>();
    let mut covered = baseline
        .map(|baseline| baseline.covered_categories().clone())
        .unwrap_or_default();
    if counts.failed_inputs == 0 && counts.retryable_failures == 0 {
        covered.extend(selected.iter().cloned());
    } else {
        covered.retain(|category| !selected.contains(category));
    }
    Ok((selected, covered))
}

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
