use import_core::pipeline::ImportSourceConfigError;
use source_reconstruction::cluster_service::ClusterServiceError;
use structure_runtime::intake::StructureImportError;

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("invalid import request: {0}")]
    Request(&'static str),
    #[error("unsupported data source platform")]
    UnsupportedPlatform,
    #[error("import task is missing")]
    MissingTask,
    #[error("import task belongs to another case")]
    ForeignCase,
    #[error("import run has no job")]
    MissingJob,
    #[error(transparent)]
    Source(#[from] ImportSourceConfigError),
    #[error(transparent)]
    Cluster(#[from] ClusterServiceError),
    #[error(transparent)]
    Import(#[from] StructureImportError),
    #[error(transparent)]
    Run(#[from] persistence_sqlite::repositories::RunRepoError),
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Job(#[from] crate::job_service::JobServiceError),
    #[error(transparent)]
    Identity(#[from] domain::structure::CanonicalIdentityError),
    #[error(transparent)]
    Control(#[from] structure_runtime::runs::StructureRunControlError),
}

impl domain::error::ServiceErrorCategory for ImportError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Request(_) | Self::MissingTask | Self::ForeignCase => {
                domain::error::ErrorCategory::Validation
            }
            Self::UnsupportedPlatform => domain::error::ErrorCategory::Unsupported,
            Self::MissingJob | Self::Run(_) | Self::Identity(_) => {
                domain::error::ErrorCategory::Internal
            }
            Self::Source(error) => error.category(),
            Self::Cluster(error) => error.category(),
            Self::Import(error) => error.category(),
            Self::Database(_) => domain::error::ErrorCategory::Io,
            Self::Job(error) => error.category(),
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
