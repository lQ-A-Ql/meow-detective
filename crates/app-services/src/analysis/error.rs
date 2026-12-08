use domain::error::{ErrorCategory, ServiceErrorCategory};

#[derive(Debug, thiserror::Error)]
pub enum AnalysisError {
    #[error("plugin analysis parameters are invalid")]
    InvalidRequest,
    #[error("plugin analysis input belongs to another case")]
    ForeignCase,
    #[error("plugin analysis request key already identifies different input")]
    Conflict,
    #[error("plugin analysis run has no job")]
    MissingJob,
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Run(#[from] persistence_sqlite::repositories::structure_run_repo::RunRepoError),
    #[error(transparent)]
    Import(#[from] structure_runtime::structure_import_service::StructureImportError),
    #[error(transparent)]
    Control(#[from] structure_runtime::structure_run_control_service::StructureRunControlError),
    #[error(transparent)]
    Identity(#[from] domain::structure::CanonicalIdentityError),
    #[error(transparent)]
    Encoding(#[from] serde_json::Error),
}

impl ServiceErrorCategory for AnalysisError {
    fn category(&self) -> ErrorCategory {
        match self {
            Self::InvalidRequest | Self::ForeignCase | Self::Conflict => ErrorCategory::Validation,
            Self::Database(error) => ServiceErrorCategory::category(error),
            Self::Import(error) => error.category(),
            Self::Control(error) => error.category(),
            Self::MissingJob | Self::Run(_) | Self::Identity(_) | Self::Encoding(_) => {
                ErrorCategory::Internal
            }
        }
    }
}
