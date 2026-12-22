mod runtime;
pub use runtime::{active_resource_policy, AppResourceRuntime};

use std::{io::Write, path::Path};

use import_core::processing::ImportAnalysisMode;
use serde::{Deserialize, Serialize};
use source_kernel::resources::{default_resource_profile, validate_process_profile};
pub use source_kernel::resources::{ProcessResourcePolicy, ResourceProfile};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AppSettings {
    pub case_root: String,
    pub image_search_paths: Vec<String>,
    pub max_import_workers: Option<u32>,
    pub max_analysis_workers: Option<u32>,
    /// Requested next-start policy, never a live process switch.
    #[serde(default = "default_resource_profile")]
    pub resource_profile: ResourceProfile,
    pub import_analysis_mode: ImportAnalysisMode,
    pub hex_chunk_bytes: u32,
    pub max_viewer_range_length: u32,
    pub max_inline_image_preview_bytes: u64,
    pub max_inline_media_preview_bytes: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error("invalid application settings: {0}")]
    Invalid(&'static str),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Profile(#[from] source_kernel::resources::ProfileError),
}

impl domain::error::ServiceErrorCategory for SettingsError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Invalid(_) | Self::Profile(_) => domain::error::ErrorCategory::Validation,
            Self::Io(_) => domain::error::ErrorCategory::Io,
            Self::Json(_) => domain::error::ErrorCategory::Parser,
        }
    }
}

impl AppSettings {
    pub fn defaults(case_root: &Path) -> Result<Self, SettingsError> {
        let case_root = case_root
            .to_str()
            .ok_or(SettingsError::Invalid("case root encoding"))?;
        Ok(Self {
            case_root: case_root.into(),
            image_search_paths: Vec::new(),
            max_import_workers: None,
            max_analysis_workers: None,
            resource_profile: default_resource_profile(),
            import_analysis_mode: ImportAnalysisMode::MetadataOnly,
            hex_chunk_bytes: 64 * 1024,
            max_viewer_range_length: 1024 * 1024,
            max_inline_image_preview_bytes: 5 * 1024 * 1024,
            max_inline_media_preview_bytes: 20 * 1024 * 1024,
        })
    }

    pub fn validate(&self) -> Result<(), SettingsError> {
        directory(&self.case_root)?;
        for path in &self.image_search_paths {
            directory(path)?;
        }
        self.validate_values()
    }

    fn validate_values(&self) -> Result<(), SettingsError> {
        if self.max_import_workers == Some(0) || self.max_analysis_workers == Some(0) {
            return Err(SettingsError::Invalid(
                "worker count must be greater than zero",
            ));
        }
        if self.hex_chunk_bytes < 1024
            || self.max_viewer_range_length < 4096
            || self.hex_chunk_bytes > self.max_viewer_range_length
            || self.max_viewer_range_length > domain::evidence_io::MAX_FILE_RANGE_LENGTH
            || self.max_inline_image_preview_bytes == 0
            || self.max_inline_media_preview_bytes == 0
        {
            return Err(SettingsError::Invalid("preview limits are invalid"));
        }
        Ok(())
    }
}

fn directory(path: &str) -> Result<(), SettingsError> {
    let path = Path::new(path);
    if !path.is_absolute() || !path.metadata()?.is_dir() {
        return Err(SettingsError::Invalid(
            "a readable absolute directory is required",
        ));
    }
    std::fs::read_dir(path)?;
    Ok(())
}

fn parent(path: &Path) -> Result<&Path, SettingsError> {
    if !path.is_absolute() {
        return Err(SettingsError::Invalid("settings path must be absolute"));
    }
    path.parent()
        .ok_or(SettingsError::Invalid("settings path has no parent"))
}

pub fn load(path: &Path) -> Result<AppSettings, SettingsError> {
    let settings = read_settings(path)?;
    settings.validate_values()?;
    Ok(settings)
}

fn read_settings(path: &Path) -> Result<AppSettings, SettingsError> {
    read_settings_with_profile_selection(path).map(|(settings, _)| settings)
}

fn read_settings_with_profile_selection(path: &Path) -> Result<(AppSettings, bool), SettingsError> {
    let root = parent(path)?;
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let cases = root.join("cases");
            std::fs::create_dir_all(&cases)?;
            return Ok((AppSettings::defaults(&cases)?, false));
        }
        Err(error) => return Err(error.into()),
    };
    // Strip the retired write-only preference, then use the same strict settings schema.
    let mut persisted: serde_json::Value = serde_json::from_slice(&bytes)?;
    if let Some(fields) = persisted.as_object_mut() {
        fields.remove("devEventTrace");
    }
    let explicit_profile = persisted.get("resourceProfile").is_some();
    Ok((serde_json::from_value(persisted)?, explicit_profile))
}

pub fn save(path: &Path, settings: AppSettings) -> Result<AppSettings, SettingsError> {
    settings.validate()?;
    validate_process_profile(settings.resource_profile)?;
    let root = parent(path)?;
    std::fs::create_dir_all(root)?;
    let mut output = tempfile::NamedTempFile::new_in(root)?;
    serde_json::to_writer_pretty(output.as_file_mut(), &settings)?;
    output.flush()?;
    output.as_file().sync_all()?;
    output.persist(path).map_err(|error| error.error)?;
    Ok(settings)
}
