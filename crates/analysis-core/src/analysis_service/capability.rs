use domain::DataSourcePlatform;

use super::error::AnalysisServiceError;
use super::MAX_ANALYSIS_SOURCE_BYTES;

pub(crate) const LINUX_UMBRELLA_KEY: &str = "LinuxArtifacts";
pub(crate) const PLUGIN_CAPABILITY_KEY: &str = "PluginArtifacts";
const ANDROID_DEVICE_KEY: &str = "AndroidDevice";
const ANDROID_PACKAGES_KEY: &str = "AndroidPackages";
const RETIRED_MACOS_KEY: &str = "MacArtifacts";
pub(crate) const REGISTRY_EXTRACTOR_VERSION: &str = "2.1.0";
pub(crate) const CONTAINERD_EXTRACTOR_VERSION: &str = "2.0.0";
pub(crate) const LINUX_SYSTEM_CONFIG_VERSION: &str = "2.0.2";
pub(crate) const LINUX_LOGIN_EXTRACTOR_VERSION: &str = "2.0.1";
const LINUX_MYSQL_EXTRACTOR_VERSION: &str = "2.0.1";
pub(crate) const EMAIL_EXTRACTOR_VERSION: &str = "2.0.1";
pub(crate) const BROWSER_EXTRACTOR_VERSION: &str = "2.0.0";
pub(crate) const WINDOWS_NATIVE_EXTRACTOR_VERSION: &str = "2.0.1";
pub(crate) const IMAGE_METADATA_EXTRACTOR_VERSION: &str = "2.0.0";

pub fn producer_version(producer: &str) -> &'static str {
    if producer.starts_with("windows.native.") {
        WINDOWS_NATIVE_EXTRACTOR_VERSION
    } else if producer.starts_with("registry.") {
        REGISTRY_EXTRACTOR_VERSION
    } else if producer.starts_with("image.metadata.") {
        IMAGE_METADATA_EXTRACTOR_VERSION
    } else if producer == "linux.docker_image" {
        CONTAINERD_EXTRACTOR_VERSION
    } else if matches!(producer, "linux.os_release" | "linux.systemd_unit") {
        LINUX_SYSTEM_CONFIG_VERSION
    } else if producer == "linux.lastlog" {
        LINUX_LOGIN_EXTRACTOR_VERSION
    } else if producer.starts_with("email.") {
        EMAIL_EXTRACTOR_VERSION
    } else if producer.starts_with("browser.") {
        BROWSER_EXTRACTOR_VERSION
    } else {
        super::ANALYSIS_EXTRACTOR_VERSION
    }
}

pub(crate) fn checkpoint_versions() -> std::collections::BTreeSet<&'static str> {
    WINDOWS_CAPABILITIES
        .iter()
        .chain(LINUX_CAPABILITIES)
        .chain(ANDROID_CAPABILITIES)
        .map(|capability| capability.extractor_version())
        .collect()
}

pub fn analysis_extraction_policy_identity() -> &'static str {
    static POLICY: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        policy_identity(
            WINDOWS_CAPABILITIES
                .iter()
                .chain(LINUX_CAPABILITIES)
                .chain(ANDROID_CAPABILITIES)
                .copied(),
        )
    });
    POLICY.as_str()
}

fn policy_identity(capabilities: impl IntoIterator<Item = AnalysisCapability>) -> String {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    digest.update(b"analysis-extraction-policy-v2");
    digest.update(super::ANALYSIS_EXTRACTOR_VERSION.as_bytes());
    for capability in capabilities {
        for value in [
            capability.key.to_owned(),
            capability.extractor_version().into(),
            format!("{:?}", capability.platform),
            format!("{:?}", capability.read_policy),
        ] {
            digest.update((value.len() as u64).to_be_bytes());
            digest.update(value.as_bytes());
        }
    }
    hex::encode(digest.finalize())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CandidateReadPolicy {
    RegistryPreload,
    Bounded(usize),
    Full,
    LinuxPathAware,
    ImageStructure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AnalysisCapability {
    pub(crate) key: &'static str,
    pub(crate) platform: DataSourcePlatform,
    pub(crate) section_label: &'static str,
    pub(crate) candidate_category: &'static str,
    pub(crate) read_policy: CandidateReadPolicy,
}

impl AnalysisCapability {
    pub(crate) fn extractor_version(self) -> &'static str {
        match self.key {
            "Registry" => REGISTRY_EXTRACTOR_VERSION,
            "LinuxSystemConfig" => LINUX_SYSTEM_CONFIG_VERSION,
            "LinuxLogin" => LINUX_LOGIN_EXTRACTOR_VERSION,
            "LinuxMysqlServices" => LINUX_MYSQL_EXTRACTOR_VERSION,
            "Email" => EMAIL_EXTRACTOR_VERSION,
            "BrowserHistory" => BROWSER_EXTRACTOR_VERSION,
            "ImageMetadata" => IMAGE_METADATA_EXTRACTOR_VERSION,
            "ProgramExecution" | "UserActivity" | "RecycleBin" | "Thumbnails" | "ResourceUsage" => {
                WINDOWS_NATIVE_EXTRACTOR_VERSION
            }
            _ => super::ANALYSIS_EXTRACTOR_VERSION,
        }
    }

    pub(crate) fn producer_prefix(self) -> &'static str {
        match self.key {
            "Registry" => "registry.",
            "BrowserHistory" => "browser.",
            "Email" => "email.",
            "EventLogs" => "evtx.",
            "ImageMetadata" => "image.metadata.",
            "ProgramExecution" => "windows.native.prefetch.",
            "UserActivity" => "windows.native.activity.",
            "RecycleBin" => "windows.native.recycle_bin.",
            "Thumbnails" => "windows.native.thumbcache.",
            "ResourceUsage" => "windows.native.sru.",
            // Plugin outputs carry the bare plugin id as extractor_id (M2
            // contract); replacements for plugin candidates use exact-id
            // deletes, so this prefix intentionally matches nothing stored.
            PLUGIN_CAPABILITY_KEY => "plugin.",
            _ if self.platform == DataSourcePlatform::Linux => "linux.",
            _ => "analysis.",
        }
    }
}

pub(crate) const WINDOWS_CAPABILITIES: &[AnalysisCapability] = &[
    capability(
        "Registry",
        DataSourcePlatform::Windows,
        "Windows Registry",
        "Registry",
        CandidateReadPolicy::RegistryPreload,
    ),
    capability(
        "BrowserHistory",
        DataSourcePlatform::Windows,
        "Browser History",
        "BrowserHistory",
        CandidateReadPolicy::Bounded(MAX_ANALYSIS_SOURCE_BYTES),
    ),
    capability(
        "Email",
        DataSourcePlatform::Windows,
        "Email",
        "Email",
        CandidateReadPolicy::Bounded(MAX_ANALYSIS_SOURCE_BYTES),
    ),
    capability(
        "EventLogs",
        DataSourcePlatform::Windows,
        "Windows Event Logs",
        "EventLogs",
        CandidateReadPolicy::Bounded(artifacts_windows::MAX_EVTX_ANALYSIS_BYTES),
    ),
    capability(
        "ImageMetadata",
        DataSourcePlatform::Windows,
        "Image metadata",
        "ImageMetadata",
        CandidateReadPolicy::ImageStructure,
    ),
    capability(
        PLUGIN_CAPABILITY_KEY,
        DataSourcePlatform::Windows,
        "应用插件",
        PLUGIN_CAPABILITY_KEY,
        CandidateReadPolicy::Full,
    ),
    windows_native("ProgramExecution", "Program execution"),
    windows_native("UserActivity", "User activity"),
    windows_native("RecycleBin", "Recycle bin"),
    windows_native("Thumbnails", "Thumbnail cache"),
    windows_native("ResourceUsage", "Resource usage"),
];

pub(crate) const LINUX_CAPABILITIES: &[AnalysisCapability] = &[
    linux_capability("LinuxJournal", "Linux 日志"),
    linux_capability("LinuxLogin", "Linux 登录记录"),
    linux_capability("LinuxCommands", "Linux 命令历史"),
    linux_capability("LinuxPackages", "Linux 软件包记录"),
    linux_capability("LinuxCron", "Linux 计划任务"),
    linux_capability("LinuxSudo", "Linux sudo/auth"),
    linux_capability("LinuxSystemConfig", "Linux 系统配置"),
    linux_capability("LinuxWebServices", "Linux Web 服务"),
    linux_capability("LinuxMysqlServices", "Linux MySQL Services"),
    capability(
        "ImageMetadata",
        DataSourcePlatform::Linux,
        "图片元数据",
        "ImageMetadata",
        CandidateReadPolicy::ImageStructure,
    ),
    capability(
        PLUGIN_CAPABILITY_KEY,
        DataSourcePlatform::Linux,
        "应用插件",
        PLUGIN_CAPABILITY_KEY,
        CandidateReadPolicy::Full,
    ),
];

pub(crate) const ANDROID_CAPABILITIES: &[AnalysisCapability] = &[
    capability(
        ANDROID_DEVICE_KEY,
        DataSourcePlatform::Android,
        "Android Device",
        ANDROID_DEVICE_KEY,
        CandidateReadPolicy::Bounded(MAX_ANALYSIS_SOURCE_BYTES),
    ),
    capability(
        ANDROID_PACKAGES_KEY,
        DataSourcePlatform::Android,
        "Android Packages",
        ANDROID_PACKAGES_KEY,
        CandidateReadPolicy::Bounded(MAX_ANALYSIS_SOURCE_BYTES),
    ),
];

const fn capability(
    key: &'static str,
    platform: DataSourcePlatform,
    section_label: &'static str,
    candidate_category: &'static str,
    read_policy: CandidateReadPolicy,
) -> AnalysisCapability {
    AnalysisCapability {
        key,
        platform,
        section_label,
        candidate_category,
        read_policy,
    }
}

const fn linux_capability(key: &'static str, section_label: &'static str) -> AnalysisCapability {
    capability(
        key,
        DataSourcePlatform::Linux,
        section_label,
        LINUX_UMBRELLA_KEY,
        CandidateReadPolicy::LinuxPathAware,
    )
}

const fn windows_native(key: &'static str, section_label: &'static str) -> AnalysisCapability {
    capability(
        key,
        DataSourcePlatform::Windows,
        section_label,
        key,
        CandidateReadPolicy::Bounded(infrastructure::constants::ARTIFACT_FILE_LIMIT_BYTES as usize),
    )
}

pub(crate) fn select_capabilities(
    platform: DataSourcePlatform,
    available: &'static [AnalysisCapability],
    requested: &[&str],
) -> Result<Vec<AnalysisCapability>, AnalysisServiceError> {
    if requested.is_empty() {
        return Ok(available.to_vec());
    }

    let mut selected = Vec::new();
    for raw_key in requested {
        let key = raw_key.trim();
        reject_retired_or_blank_key(key)?;
        if key == LINUX_UMBRELLA_KEY {
            ensure_platform_match(key, platform, DataSourcePlatform::Linux)?;
            append_unique(
                &mut selected,
                LINUX_CAPABILITIES.iter().copied().filter(|capability| {
                    capability.read_policy != CandidateReadPolicy::ImageStructure
                }),
            );
            continue;
        }

        // Look up the platform's own list first so capabilities valid on both
        // platforms (e.g. PluginArtifacts) bind to the right platform entry;
        // the global fallback keeps cross-platform keys a typed `Unsupported`
        // instead of "unknown capability".
        let capability = match available.iter().find(|capability| capability.key == key) {
            Some(capability) => *capability,
            None => find_capability(key).ok_or_else(|| {
                AnalysisServiceError::InvalidInput(format!("unknown analysis capability `{key}`"))
            })?,
        };
        ensure_platform_match(key, platform, capability.platform)?;
        append_unique(&mut selected, std::iter::once(capability));
    }
    Ok(selected)
}

pub(crate) fn find_capability(key: &str) -> Option<AnalysisCapability> {
    WINDOWS_CAPABILITIES
        .iter()
        .chain(LINUX_CAPABILITIES)
        .chain(ANDROID_CAPABILITIES)
        .find(|capability| capability.key == key)
        .copied()
}

/// The plugin capability is enabled only when the loaded plugin set for the
/// run platform is non-empty (design doc §2.2); with no plugins — or
/// `plugins.enabled=false` — the capability drops out so plugin discovery and
/// extraction stay zero-overhead.
pub(crate) fn retain_active_plugin_capability(
    selected: &mut Vec<AnalysisCapability>,
    plugins_available: bool,
) {
    if !plugins_available {
        selected.retain(|capability| capability.key != PLUGIN_CAPABILITY_KEY);
    }
}

pub(crate) fn reject_retired_or_blank_key(key: &str) -> Result<(), AnalysisServiceError> {
    if key.eq_ignore_ascii_case(RETIRED_MACOS_KEY) {
        return Err(AnalysisServiceError::Unsupported(
            RETIRED_MACOS_KEY.to_string(),
        ));
    }
    if key.is_empty() {
        return Err(AnalysisServiceError::InvalidInput(
            "analysis capability must not be blank".to_string(),
        ));
    }
    Ok(())
}

pub(crate) fn ensure_platform_match(
    key: &str,
    source_platform: DataSourcePlatform,
    capability_platform: DataSourcePlatform,
) -> Result<(), AnalysisServiceError> {
    if source_platform == capability_platform {
        return Ok(());
    }
    Err(AnalysisServiceError::platform_mismatch(
        key,
        source_platform,
        capability_platform,
    ))
}

fn append_unique(
    selected: &mut Vec<AnalysisCapability>,
    capabilities: impl IntoIterator<Item = AnalysisCapability>,
) {
    for capability in capabilities {
        if !selected.iter().any(|item| item.key == capability.key) {
            selected.push(capability);
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/analysis_service/capability.rs"]
mod tests;
