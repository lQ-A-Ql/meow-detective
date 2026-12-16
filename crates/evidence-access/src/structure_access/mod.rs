mod block_mapping;
mod block_view;
mod deep;
mod file_session;
mod leaf_content;
mod lvm_mapping;
mod mapping_error;
mod md_mapping;
mod operation_reader;
mod plan;
mod read_operations;
mod registered;
mod source_binding;
pub use registered::{
    acquire_registered_scope, plan_registered_access, plan_registered_access_with_plan,
    verify_registered_access, verify_registered_access_with_plan,
    verify_registered_access_with_prepared, verify_registered_access_with_scope,
    RegisteredAccessRequest, BTRFS_FILE_TARGET_PREFIX, CEPHFS_FILE_TARGET_PREFIX,
    REGISTERED_READ_POLICY,
};

pub use block_mapping::{
    plan_registered_block_mapping, BlockMappingDependency, BlockMappingNode, NativeBlockMapping,
    RegisteredBlockMapping,
};
pub use block_view::{registered_block_view_id, version_block_view_id};
pub use file_session::{RegisteredFileSession, RegisteredFileSessionError};
pub use lvm_mapping::{
    plan_registered_lvm_mapping, LvmMappedSpan, LvmMappedTarget, RegisteredLvmMapping,
};
pub use mapping_error::RegisteredMappingError;
pub use md_mapping::{plan_registered_md_mapping, MdMemberMapping, RegisteredMdMapping};
pub use plan::{
    open_verified_view, plan_target_access, AccessTarget, TargetAccessError, TargetAccessPlan,
    TargetAccessRequest,
};
pub use read_operations::{
    expand_registered_read_operations, plan_registered_read_operations,
    prepare_registered_read_operations, RegisteredPreparedPlan, RegisteredReadPlanPage,
    NATIVE_OPERATION_PAGE_BYTES,
};
pub(crate) use source_binding::bind_version_sources;
pub use source_binding::BoundMappingSource;
pub use source_kernel::source_runtime::VerifiedView;

pub use crate::structure_observation::{
    prepare_source_observations, read_source_observations, ObservationPublication,
    PreparedSourceObservations, StructureObservationError,
};
