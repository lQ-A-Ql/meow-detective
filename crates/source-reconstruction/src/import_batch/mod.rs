//! Image batch intake, immutable manifests and batch-scoped timeline queries.

#[cfg(feature = "test-fixtures")]
mod collection_publication;
mod events;
mod manifest_summary;
mod member_binding;
mod plan;

#[cfg(feature = "test-fixtures")]
pub use collection_publication::validate_collection_publication;
pub use events::get_import_batch_events;
pub use manifest_summary::{read_manifest_summary, ManifestSummary};
#[cfg(feature = "test-fixtures")]
pub use plan::write_manifest;
pub use plan::{
    import_manifest_path, plan_image_batch, register_batch, render_manifest, validate_manifest,
    verify_import_manifest_bytes, write_manifest_payload, ImageBatchPlan, ImageMemberPlan,
    SkippedEntry,
};

use domain::error::{ErrorCategory, ServiceErrorCategory};
use evidence_access::datasource_service;

#[derive(Debug, thiserror::Error)]
pub enum ImportBatchError {
    #[error(transparent)]
    ImportConfig(#[from] datasource_service::ImportSourceConfigError),
    #[error(transparent)]
    CollectionPlan(#[from] datasource_service::CollectionPlanError),
    #[error(transparent)]
    Classification(#[from] datasource_service::DataSourceError),
    #[error("unsupported image source")]
    Unsupported,
    #[error("import batch is incomplete")]
    Incomplete,
    #[error("the import folder must be a readable directory")]
    InvalidRoot,
    #[error("import batch identity is invalid")]
    InvalidBatch,
    #[error("the selected folder contains no supported E01/RAW images")]
    NoSupportedImages,
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Db(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("import cancelled")]
    Cancelled,
}

impl ServiceErrorCategory for ImportBatchError {
    fn category(&self) -> ErrorCategory {
        match self {
            Self::ImportConfig(error) => error.category(),
            Self::CollectionPlan(error) => error.category(),
            Self::Classification(error) => error.category(),
            Self::Unsupported => ErrorCategory::Unsupported,
            Self::Incomplete | Self::InvalidRoot | Self::InvalidBatch | Self::NoSupportedImages => {
                ErrorCategory::Validation
            }
            Self::Io(_) | Self::Db(_) => ErrorCategory::Io,
            Self::Json(_) => ErrorCategory::Internal,
            Self::Cancelled => ErrorCategory::Cancelled,
        }
    }
}

pub type Result<T> = std::result::Result<T, ImportBatchError>;
