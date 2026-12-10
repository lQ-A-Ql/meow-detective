use std::collections::BTreeSet;

use domain::structure::{
    ReadPriority, SourceCaptureRef, StructureGoal, StructureRequest, StructureResourcePolicy,
    VersionSelection,
};

impl super::Fixture {
    pub fn request(&self, captures: Vec<SourceCaptureRef>) -> StructureRequest {
        StructureRequest {
            case_id: self.case_id.0.clone(),
            source_scope: captures,
            targets: vec![],
            version_selection: VersionSelection::Current,
            goals: BTreeSet::from([StructureGoal::Inventory]),
            analysis_profiles: BTreeSet::new(),
            resource_policy: StructureResourcePolicy {
                bytes: source_kernel::resource_budget::GLOBAL_BYTES,
                readers: 2,
                handles: 64,
                cpu: 2,
                io_domains: 2,
                priority: ReadPriority::Normal,
                deadline_unix_ms: None,
                active_work_items: 64,
                page_rows: 512,
                page_bytes: 1024 * 1024,
            },
            adapter_hints: BTreeSet::new(),
        }
    }
}
