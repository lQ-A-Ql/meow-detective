use reader_budget::resource_budget::*;
use std::sync::{atomic::AtomicBool, Arc};

const WORKSPACE_BYTES: u64 = 1020 * MIB;
const TEST_CATALOG_DEMAND: u64 = 180 * MIB;

fn fixture_workspace_request() -> Resources {
    Resources {
        bytes: WORKSPACE_BYTES,
        ..Default::default()
    }
}

#[path = "resource_owner.rs"]
mod owner;
#[path = "resource_phase_progress.rs"]
mod phases;
