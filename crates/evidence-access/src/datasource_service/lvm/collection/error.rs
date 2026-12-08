#[derive(Debug, thiserror::Error)]
pub enum CollectionPlanError {
    #[error("collection discovery cancelled")]
    Cancelled,
    #[error("collection image access failed: {0}")]
    Io(#[source] std::io::Error),
    #[error("collection image discovery failed: {0}")]
    Probe(#[from] crate::datasource_service::DataSourceError),
    #[error("collection LVM metadata failed: {0}")]
    Lvm(#[from] fs_lvm::LvmError),
    #[error("collection physical volume discovery failed: {0}")]
    PhysicalVolume(String),
    #[error("collection contains duplicate source or PV identities")]
    DuplicateIdentity,
    #[error("collection member does not match the shared image plan")]
    MemberMismatch,
    #[error("collection source metadata validation failed: {0}")]
    Content(crate::source_runtime::content::ContentError),
    #[error("collection Btrfs pool discovery failed: {0}")]
    Btrfs(#[from] crate::btrfs_pool::BtrfsSourceError),
    #[error("collection MD discovery failed: {0}")]
    MdRaid(#[from] fs_lvm::mdraid::MdRaidError),
}

impl From<crate::source_runtime::content::ContentError> for CollectionPlanError {
    fn from(error: crate::source_runtime::content::ContentError) -> Self {
        match error {
            crate::source_runtime::content::ContentError::Cancelled => Self::Cancelled,
            crate::source_runtime::content::ContentError::Io(error) => Self::from(error),
            error => Self::Content(error),
        }
    }
}

impl From<std::io::Error> for CollectionPlanError {
    fn from(error: std::io::Error) -> Self {
        if error.kind() == std::io::ErrorKind::Interrupted {
            Self::Cancelled
        } else {
            Self::Io(error)
        }
    }
}

impl domain::error::ServiceErrorCategory for CollectionPlanError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Cancelled => domain::error::ErrorCategory::Cancelled,
            Self::Io(_) => domain::error::ErrorCategory::Io,
            Self::Probe(error) => error.category(),
            _ => domain::error::ErrorCategory::Validation,
        }
    }
}
