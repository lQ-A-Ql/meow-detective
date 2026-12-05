//! Ceph activities over explicitly authorized, published source captures.

mod binding;
mod capabilities;
mod cephfs;
mod collection;
mod errors;
mod evidence;
mod inventory_dependencies;
mod payload;
mod planning;
mod publication;
mod rbd;
mod scope;
mod source;
mod validation;

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use super::{ExecutableRegistry, RuntimeError};

pub use capabilities::catalog_ceph_seed;
pub(super) use capabilities::expected as output_capabilities;
pub use payload::{
    NativeCephDiscovery, NativeCephInventory, NativeCephKvState, NativeCephResult,
    NativeCephSourceEvidence, NativeRbdPlan, NativeRbdPublication,
};
pub use rbd::rbd_plan_target;

pub const NATIVE_CEPH_VERSION: &str = "native-ceph/1";
pub const NATIVE_CEPH_PUBLISHED_ROLE: &str = "native-ceph-published";
pub const NATIVE_CEPH_SOURCE_ROLE: &str = "native-ceph-source";
pub const NATIVE_CEPH_RBD_PLAN_ROLE: &str = "native-ceph-rbd-plan";
pub const NATIVE_CEPHFS_PRESENCE_ROLE: &str = "native-cephfs-presence";
pub const NATIVE_CEPHFS_PUBLISHED_ROLE: &str = "native-cephfs-published";

#[derive(Default)]
struct NativeCephState {
    sources: BTreeMap<String, SourceBinding>,
    plans: BTreeMap<String, (NativeRbdPlan, String)>,
}

#[derive(Clone)]
struct SourceBinding {
    input: super::native_discovery::NativeInputBinding,
    evidence: NativeCephSourceEvidence,
    producer: String,
    scope_id: String,
    import_set_id: Option<String>,
}

pub fn register_native_ceph(registry: &mut ExecutableRegistry) -> Result<(), RuntimeError> {
    let state = Arc::new(Mutex::new(NativeCephState::default()));
    registry.register(Box::new(source::CephSourceOperation {
        state: state.clone(),
    }))?;
    registry.register(Box::new(collection::CephCollectionOperation {
        state: state.clone(),
    }))?;
    registry.register(Box::new(rbd::CephRbdOperation { state }))?;
    registry.register(Box::new(cephfs::CephFsPresenceOperation {
        published: false,
    }))?;
    registry.register(Box::new(cephfs::CephFsPresenceOperation {
        published: true,
    }))
}

fn state_error() -> RuntimeError {
    RuntimeError::Io(std::io::Error::other(
        "native Ceph activity state is poisoned",
    ))
}
