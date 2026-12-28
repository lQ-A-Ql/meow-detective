use domain::DataSourcePlatform;
use import_core::processing::ImportAnalysisMode;

use super::ImportError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportSourceKind {
    Auto,
    LinuxEvidenceSet,
    LocalDisk,
}

impl ImportSourceKind {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::LinuxEvidenceSet => "linuxEvidenceSet",
            Self::LocalDisk => "localDisk",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ImportSettings {
    pub analysis_mode: ImportAnalysisMode,
    pub max_import_workers: Option<usize>,
    pub max_analysis_workers: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct ImportRequest {
    pub client_request_key: String,
    pub source_path: String,
    pub source_kind: ImportSourceKind,
    pub platform: DataSourcePlatform,
    pub profile: Option<String>,
    pub settings: ImportSettings,
}

impl ImportRequest {
    pub(super) fn validate(&self) -> Result<(), ImportError> {
        if self.platform == DataSourcePlatform::Unknown
            || (!cfg!(feature = "android") && self.platform == DataSourcePlatform::Android)
        {
            return Err(ImportError::UnsupportedPlatform);
        }
        if self.client_request_key.trim().is_empty()
            || self.client_request_key.len() > 512
            || self.client_request_key.chars().any(char::is_control)
        {
            return Err(ImportError::Request("client request key is invalid"));
        }
        if self.source_kind == ImportSourceKind::LinuxEvidenceSet
            && self.platform != DataSourcePlatform::Linux
        {
            return Err(ImportError::Request(
                "evidence set requires the Linux platform",
            ));
        }
        if self.source_kind == ImportSourceKind::LocalDisk
            && self.platform != DataSourcePlatform::Windows
        {
            return Err(ImportError::Request(
                "local disk requires the Windows platform",
            ));
        }
        Ok(())
    }
}
