mod binding;
mod catalog_input;
mod collection;
mod inputs;
mod inventory;
mod lvm_publications;
mod materialization;
mod materialization_capabilities;
mod payload;
mod probe;
mod probe_execution;
mod proposal;
mod source_seed;
mod validation;

pub use catalog_input::{catalog_input_bindings, load_catalog_probe, NativeCatalogProbeInput};
pub(super) use inventory::record_inventory;
pub(super) use materialization_capabilities::expected_capabilities as derived_capabilities;
pub use payload::{
    DerivedPublicationResult, NativeCatalogPublication, NativeInputBinding, NativeObservationKind,
    NativeObservationResult, NativePlanReference, NativeStoragePlan,
};
pub use probe::native_source_seed;
pub(super) use validation::NativeBindingIndex;

pub(super) fn output_capabilities(
    result: &NativeObservationResult,
    subject: &domain::structure::ActivitySubject,
    scope: &str,
) -> Result<Vec<super::frontier::CapabilityEntry>, RuntimeError> {
    match result.kind {
        NativeObservationKind::Probe => probe::expected_capabilities(result, subject, scope),
        NativeObservationKind::Collection => {
            collection::expected_capabilities(result, subject, scope)
        }
    }
}

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use evidence_access::datasource_service::{FrozenCollectionSource, ProbedCollectionSource};

use super::{ExecutableRegistry, RuntimeError};

pub const NATIVE_SOURCE_ROLE: &str = "native-source";
pub const STORAGE_MEMBER_ROLE: &str = "storage-member";
pub const FILESYSTEM_CANDIDATE_ROLE: &str = "native-filesystem-candidate";
pub const BLUESTORE_CANDIDATE_ROLE: &str = "native-bluestore-candidate";
pub const NATIVE_ADAPTER_VERSION: &str = "native-discovery/6";

struct PreparedInput {
    binding: NativeInputBinding,
    frozen: FrozenCollectionSource,
    probed: Option<ProbedCollectionSource>,
    scope_id: String,
    producer: String,
    groups: std::collections::BTreeSet<String>,
    lvm_members: std::collections::BTreeSet<String>,
    lvm_groups: BTreeMap<String, std::collections::BTreeSet<String>>,
}

#[derive(Default)]
struct NativeState {
    inputs: BTreeMap<String, Arc<PreparedInput>>,
    plans: BTreeMap<String, (NativePlanReference, String)>,
}

pub fn register_native_discovery(registry: &mut ExecutableRegistry) -> Result<(), RuntimeError> {
    let state = Arc::new(Mutex::new(NativeState::default()));
    for kind in [
        domain::structure::CapabilityKind::AcquiredBytes,
        domain::structure::CapabilityKind::BlockRange,
    ] {
        registry.register(Box::new(probe::ProbeOperation {
            kind,
            state: state.clone(),
        }))?;
    }
    registry.register(Box::new(collection::CollectionOperation {
        state: state.clone(),
    }))?;
    registry.register(Box::new(materialization::MaterializeOperation {
        state,
        lvm_publications: lvm_publications::LvmPublications::default(),
    }))?;
    Ok(())
}

fn state_error() -> RuntimeError {
    RuntimeError::Io(std::io::Error::other(
        "native discovery state lock poisoned",
    ))
}

#[cfg(test)]
#[path = "../../tests/unit/native_discovery_bindings.rs"]
mod tests;
