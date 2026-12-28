use std::path::{Path, PathBuf};

use domain::{DataSourceKind, DataSourcePlatform};

use super::ImportSourceConfigError;
use crate::datasource_service;

/// Bounded import configuration prepared before the Tauri job orchestration starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportSourceConfig {
    pub source_path: PathBuf,
    pub source_path_display: String,
    pub source_name: String,
    pub kind: DataSourceKind,
    pub platform: DataSourcePlatform,
    pub profile: Option<String>,
    pub mode: ImportSourceMode,
    pub import_set: Option<ImportSetMemberConfig>,
    pub collection_plan: Option<std::sync::Arc<datasource_service::ImageCollectionPlan>>,
    pub existing_data_source_id: Option<domain::DataSourceId>,
    pub prepared_probe: Option<datasource_service::ImageFilesystemProbe>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportSetMemberConfig {
    pub import_set_id: String,
    pub member_index: u32,
    pub member_count: u32,
}

/// Import source mode derived from source classification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportSourceMode {
    LogicalDirectory,
    LogicalArchive,
    Image { staging_kind: &'static str },
}

impl ImportSourceConfig {
    pub fn from_registered(
        source: &domain::DataSource,
        platform: DataSourcePlatform,
        profile: Option<String>,
    ) -> Result<Self, ImportSourceConfigError> {
        ensure_supported_import_platform(platform)?;
        ensure_kind_matches_platform(&source.kind, platform)?;
        let mode = import_source_mode(&source.kind)
            .ok_or(ImportSourceConfigError::UnsupportedSourceType)?;
        Ok(Self {
            source_path: source.source_path.clone(),
            source_path_display: source.source_path.display().to_string(),
            source_name: source.name.clone(),
            kind: source.kind.clone(),
            platform,
            profile,
            mode,
            import_set: None,
            collection_plan: None,
            existing_data_source_id: Some(source.id.clone()),
            prepared_probe: None,
        })
    }

    pub fn for_nested_range(source: &domain::DataSource, platform: DataSourcePlatform) -> Self {
        Self {
            source_path: source.source_path.clone(),
            source_path_display: source.name.clone(),
            source_name: source.name.clone(),
            kind: DataSourceKind::NestedRange,
            platform,
            profile: None,
            mode: ImportSourceMode::Image {
                staging_kind: "NestedRange",
            },
            import_set: None,
            collection_plan: None,
            existing_data_source_id: Some(source.id.clone()),
            prepared_probe: None,
        }
    }
    pub fn is_image_backed(&self) -> bool {
        matches!(self.mode, ImportSourceMode::Image { .. })
    }

    pub fn staging_kind(&self) -> Option<&'static str> {
        match self.mode {
            ImportSourceMode::LogicalDirectory | ImportSourceMode::LogicalArchive => None,
            ImportSourceMode::Image { staging_kind } => Some(staging_kind),
        }
    }
}

pub fn prepare_import_source_config(
    source_path: &str,
    platform: DataSourcePlatform,
    profile: Option<String>,
) -> Result<ImportSourceConfig, ImportSourceConfigError> {
    let mut config = prepare_import_source_config_from_path_with_kind(source_path, platform, None)?;
    config.profile = profile;
    Ok(config)
}

pub fn prepare_import_source_config_with_kind(
    source_path: &str,
    platform: DataSourcePlatform,
    profile: Option<String>,
    kind_hint: Option<DataSourceKind>,
) -> Result<ImportSourceConfig, ImportSourceConfigError> {
    let mut config =
        prepare_import_source_config_from_path_with_kind(source_path, platform, kind_hint)?;
    config.profile = profile;
    Ok(config)
}

pub fn prepare_import_source_config_from_path(
    source_path: &str,
    platform: DataSourcePlatform,
) -> Result<ImportSourceConfig, ImportSourceConfigError> {
    prepare_import_source_config_from_path_with_kind(source_path, platform, None)
}

pub fn prepare_import_source_config_from_path_with_kind(
    source_path: &str,
    platform: DataSourcePlatform,
    kind_hint: Option<DataSourceKind>,
) -> Result<ImportSourceConfig, ImportSourceConfigError> {
    ensure_supported_import_platform(platform)?;
    let path = PathBuf::from(source_path);
    if kind_hint == Some(DataSourceKind::LocalDisk) {
        if platform != DataSourcePlatform::Windows {
            return Err(ImportSourceConfigError::UnsupportedPlatform);
        }
        if !evidence_core::LocalDiskReader::is_supported_path(&path) {
            return Err(ImportSourceConfigError::UnsupportedSourceType);
        }
    } else {
        validate_import_source_for_filesystem(&path)?;
    }
    let kind = match kind_hint {
        Some(kind) => kind,
        None => datasource_service::classify_data_source_path(&path)?,
    };
    ensure_kind_matches_platform(&kind, platform)?;
    let source_name = derive_source_name(&path);
    let mode = import_source_mode(&kind).ok_or(ImportSourceConfigError::UnsupportedSourceType)?;

    Ok(ImportSourceConfig {
        source_path: path,
        source_path_display: source_path.to_string(),
        source_name,
        kind,
        platform,
        profile: None,
        mode,
        import_set: None,
        collection_plan: None,
        existing_data_source_id: None,
        prepared_probe: None,
    })
}

fn ensure_supported_import_platform(
    platform: DataSourcePlatform,
) -> Result<(), ImportSourceConfigError> {
    if !cfg!(feature = "android") && platform == DataSourcePlatform::Android {
        return Err(ImportSourceConfigError::AndroidUnavailable);
    }
    if platform == DataSourcePlatform::Unknown {
        return Err(ImportSourceConfigError::UnsupportedPlatform);
    }
    Ok(())
}

fn ensure_kind_matches_platform(
    kind: &DataSourceKind,
    platform: DataSourcePlatform,
) -> Result<(), ImportSourceConfigError> {
    if *kind == DataSourceKind::AndroidSparse && platform != DataSourcePlatform::Android {
        return Err(ImportSourceConfigError::AndroidSparsePlatformMismatch);
    }
    Ok(())
}

fn validate_import_source_for_filesystem(path: &Path) -> Result<(), ImportSourceConfigError> {
    let metadata = std::fs::metadata(path)
        .map_err(|_| ImportSourceConfigError::MissingOrInaccessibleSource)?;
    if metadata.is_dir() || metadata.is_file() {
        Ok(())
    } else {
        Err(ImportSourceConfigError::UnsupportedSourceType)
    }
}

fn derive_source_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "data_source".to_string())
}

fn import_source_mode(kind: &DataSourceKind) -> Option<ImportSourceMode> {
    match kind {
        DataSourceKind::LogicalDirectory => Some(ImportSourceMode::LogicalDirectory),
        DataSourceKind::LogicalArchive => Some(ImportSourceMode::LogicalArchive),
        DataSourceKind::AndroidSparse => Some(ImportSourceMode::Image {
            staging_kind: "AndroidSparse",
        }),
        DataSourceKind::E01 => Some(ImportSourceMode::Image {
            staging_kind: "E01",
        }),
        DataSourceKind::Raw => Some(ImportSourceMode::Image {
            staging_kind: "Raw",
        }),
        DataSourceKind::LocalDisk => Some(ImportSourceMode::Image {
            staging_kind: "LocalDisk",
        }),
        DataSourceKind::CephRbd
        | DataSourceKind::CephFs
        | DataSourceKind::MdRaid
        | DataSourceKind::LvmLogicalVolume
        | DataSourceKind::BtrfsPool
        | DataSourceKind::NestedRange => None,
    }
}
