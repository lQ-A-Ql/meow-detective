use import_core::pipeline::ImportSourceConfigError;
use source_reconstruction::import_batch::ImportBatchError;
use structure_runtime::intake::StructureImportError;

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("invalid import request: {0}")]
    Request(&'static str),
    #[error("unsupported data source platform")]
    UnsupportedPlatform,
    #[error("import task is missing")]
    MissingTask,
    #[error("import run has no job")]
    MissingJob,
    #[error(transparent)]
    Source(#[from] ImportSourceConfigError),
    #[error(transparent)]
    Batch(#[from] ImportBatchError),
    #[error(transparent)]
    Import(#[from] StructureImportError),
    #[error(transparent)]
    Run(#[from] persistence_sqlite::repositories::RunRepoError),
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Identity(#[from] domain::structure::CanonicalIdentityError),
    #[error(transparent)]
    Control(#[from] structure_runtime::runs::StructureRunControlError),
}

impl domain::error::ServiceErrorCategory for ImportError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Request(_) | Self::MissingTask => domain::error::ErrorCategory::Validation,
            Self::UnsupportedPlatform => domain::error::ErrorCategory::Unsupported,
            Self::MissingJob | Self::Run(_) | Self::Identity(_) => {
                domain::error::ErrorCategory::Internal
            }
            Self::Source(error) => error.category(),
            Self::Batch(error) => error.category(),
            Self::Import(error) => error.category(),
            Self::Database(_) => domain::error::ErrorCategory::Io,
            Self::Control(error) => error.category(),
        }
    }

    fn user_message(&self) -> Option<&'static str> {
        match self {
            Self::Import(StructureImportError::InputSettings) => Some(
                "Import settings or input changed; close the dialog and confirm a new import operation.",
            ),
            _ => None,
        }
    }
}
