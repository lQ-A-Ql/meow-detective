mod deep;
mod file_session;
mod plan;
mod registered;
pub use registered::{
    acquire_registered_scope, plan_registered_access, verify_registered_access,
    RegisteredAccessRequest, BTRFS_FILE_TARGET_PREFIX, CEPHFS_FILE_TARGET_PREFIX,
    REGISTERED_READ_POLICY,
};

pub use file_session::{RegisteredFileSession, RegisteredFileSessionError};
pub(crate) use plan::{open_discovery_view, plan_discovery_access};
pub use plan::{
    open_verified_view, plan_target_access, AccessTarget, TargetAccessError, TargetAccessPlan,
    TargetAccessRequest,
};
pub use source_kernel::source_runtime::range_view::VerifiedView;
