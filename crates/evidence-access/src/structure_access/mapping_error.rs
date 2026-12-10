#[derive(Debug, thiserror::Error)]
pub enum RegisteredMappingError {
    #[error(transparent)]
    Resource(#[from] source_kernel::resource_budget::ResourceError),
    #[error("native mapping size calculation overflowed")]
    Overflow,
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
    Mapping(crate::lvm::LvmRangePlanError),
    #[error(transparent)]
    Md(#[from] crate::mdraid::MdRaidPlanError),
    #[error(transparent)]
    MdRange(fs_lvm::mdraid::read_plan::MdReadPlanError),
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

impl From<crate::lvm::LvmRangePlanError> for RegisteredMappingError {
    fn from(error: crate::lvm::LvmRangePlanError) -> Self {
        use crate::lvm::LvmRangePlanError;
        use fs_lvm::read_plan::NativeLvReadPlanError;
        match error {
            LvmRangePlanError::Mapping(
                NativeLvReadPlanError::TraversalLimit { required, limit }
                | NativeLvReadPlanError::SpanLimit { required, limit },
            ) => Self::limit(
                domain::structure::ResourceKind::ReadOperations,
                required,
                limit,
            ),
            LvmRangePlanError::Mapping(NativeLvReadPlanError::ReadBytesLimit {
                required,
                limit,
            }) => Self::limit(domain::structure::ResourceKind::Bytes, required, limit),
            LvmRangePlanError::Mapping(NativeLvReadPlanError::RangeOverflow) => Self::Overflow,
            LvmRangePlanError::Mapping(NativeLvReadPlanError::Unsupported { .. }) => {
                Self::Unsupported
            }
            LvmRangePlanError::Mapping(
                NativeLvReadPlanError::ThinMetadataRequired
                | NativeLvReadPlanError::MetadataReadRequired { .. },
            ) => Self::MissingInput,
            LvmRangePlanError::Mapping(NativeLvReadPlanError::ThinContinuationChanged) => {
                Self::Changed
            }
            error => Self::Mapping(error),
        }
    }
}

impl From<fs_lvm::mdraid::read_plan::MdReadPlanError> for RegisteredMappingError {
    fn from(error: fs_lvm::mdraid::read_plan::MdReadPlanError) -> Self {
        use fs_lvm::mdraid::read_plan::MdReadPlanError;
        match error {
            MdReadPlanError::StepLimit { required, limit }
            | MdReadPlanError::InputLimit { required, limit } => Self::limit(
                domain::structure::ResourceKind::ReadOperations,
                required as u64,
                limit as u64,
            ),
            MdReadPlanError::Overflow => Self::Overflow,
            MdReadPlanError::Unsupported(_) => Self::Unsupported,
            MdReadPlanError::MissingMember(_) => Self::MissingInput,
            error => Self::MdRange(error),
        }
    }
}

impl From<crate::mdraid::read_plan::MdRangePlanError> for RegisteredMappingError {
    fn from(error: crate::mdraid::read_plan::MdRangePlanError) -> Self {
        match error {
            crate::mdraid::read_plan::MdRangePlanError::Preparation(error) => error.into(),
            crate::mdraid::read_plan::MdRangePlanError::Mapping(error) => error.into(),
        }
    }
}

impl RegisteredMappingError {
    pub(super) fn limit(
        resource: domain::structure::ResourceKind,
        required: u64,
        limit: u64,
    ) -> Self {
        source_kernel::resource_budget::ResourceError::Limit {
            resource,
            required,
            limit,
        }
        .into()
    }
}
