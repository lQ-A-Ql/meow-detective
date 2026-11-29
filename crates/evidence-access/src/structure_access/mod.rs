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
    acquire_registered_scope, plan_registered_access, verify_registered_access,
    RegisteredAccessRequest, BTRFS_FILE_TARGET_PREFIX, CEPHFS_FILE_TARGET_PREFIX,
    REGISTERED_READ_POLICY,
};

pub use block_mapping::{
    plan_registered_block_mapping, BlockMappingDependency, BlockMappingNode, NativeBlockMapping,
    RegisteredBlockMapping,
};
pub use block_view::registered_block_view_id;
pub use file_session::{RegisteredFileSession, RegisteredFileSessionError};
pub use lvm_mapping::{
    plan_registered_lvm_mapping, LvmMappedSpan, LvmMappedTarget, RegisteredLvmMapping,
};
pub use mapping_error::RegisteredMappingError;
pub use md_mapping::{plan_registered_md_mapping, MdMemberMapping, RegisteredMdMapping};
pub(crate) use plan::{open_discovery_view, plan_discovery_access};
pub use plan::{
    open_verified_view, plan_target_access, AccessTarget, TargetAccessError, TargetAccessPlan,
    TargetAccessRequest,
};
pub use read_operations::plan_registered_read_operations;
pub use source_binding::BoundMappingSource;
pub use source_kernel::source_runtime::range_view::VerifiedView;
