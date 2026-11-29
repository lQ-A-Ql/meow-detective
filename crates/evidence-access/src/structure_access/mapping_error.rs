#[derive(Debug, thiserror::Error)]
pub enum RegisteredMappingError {
    #[error("native mapping expansion exceeds its bounded node or depth budget")]
    Limit,
    #[error("native mapping expansion contains a source dependency cycle")]
    Cycle,
    #[error("native range mapping is unsupported for this source")]
    Unsupported,
    #[error("native range mapping has no fixed version")]
    MissingVersion,
    #[error("native range mapping differs from its fixed version")]
    Changed,
    #[error("native range mapping input is missing or ambiguous")]
    MissingInput,
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Lvm(#[from] crate::lvm::LvmPlanError),
    #[error(transparent)]
    Mapping(#[from] crate::lvm::LvmRangePlanError),
    #[error(transparent)]
    Md(#[from] crate::mdraid::MdRaidPlanError),
    #[error(transparent)]
    MdRange(#[from] fs_lvm::mdraid::read_plan::MdReadPlanError),
    #[error(transparent)]
    Access(#[from] super::TargetAccessError),
    #[error(transparent)]
    Range(#[from] domain::structure::ByteRangeError),
    #[error(transparent)]
    Ranges(#[from] domain::structure::ByteRangeSetError),
    #[error(transparent)]
    Identity(#[from] domain::structure::CanonicalIdentityError),
    #[error(transparent)]
    Operation(#[from] domain::structure::OperationModelError),
    #[error(transparent)]
    View(#[from] domain::structure::ViewModelError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}
