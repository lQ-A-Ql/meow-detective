use std::{collections::BTreeSet, sync::Arc};

use domain::structure::{
    RunReference, SourceCaptureRef, StructureGoal, StructureInputRef, StructureSubmission,
    VersionSelection,
};
use domain::structure_query::{PlanRunRequest, RunRequest};
use persistence_sqlite::repositories::DataSourceRepo;
use source_kernel::source_db::ActiveCase;

use super::{Result, RuntimeCapabilityPort, StructureRunControlError, StructureRunControlService};

impl StructureRunControlService {
    pub fn discover_storage(
        &self,
        active: &ActiveCase,
        sources: Vec<SourceCaptureRef>,
        client_request_key: String,
        capabilities: Arc<dyn RuntimeCapabilityPort>,
    ) -> Result<RunReference> {
        let submission = storage_submission(active, sources)?;
        let planned = self.plan(
            active,
            &PlanRunRequest {
                submission,
                client_request_key,
            },
        )?;
        self.start_with_capabilities(
            active,
            &RunRequest {
                case_id: planned.reference.case_id,
                run_id: planned.reference.run_id,
            },
            capabilities,
        )
    }
}

fn storage_submission(
    active: &ActiveCase,
    sources: Vec<SourceCaptureRef>,
) -> Result<StructureSubmission> {
    if sources.is_empty() || sources.len() > 1024 {
        return Err(StructureRunControlError::InvalidRequest);
    }
    let case_id = active.meta.id.0.clone();
    let conn = active.write_session()?;
    let registry = DataSourceRepo::new(&*conn);
    let mut inputs = Vec::new();
    for capture in sources {
        let id = domain::DataSourceId(capture.source.source_id.clone());
        if capture.source.case_id != case_id
            || !matches!(
                registry.source_kind(&id)?,
                domain::DataSourceKind::Raw
                    | domain::DataSourceKind::E01
                    | domain::DataSourceKind::LvmLogicalVolume
                    | domain::DataSourceKind::MdRaid
            )
        {
            return Err(StructureRunControlError::InvalidRequest);
        }
        inputs.push(StructureInputRef::Registered { capture });
    }
    Ok(StructureSubmission {
        case_id,
        inputs,
        targets: Vec::new(),
        version_selection: VersionSelection::Current,
        goals: BTreeSet::from([StructureGoal::Inventory]),
        analysis_profiles: BTreeSet::new(),
        resource_policy: crate::structure_import_service::resource_policy(),
        adapter_hints: [
            "native-probe-physical",
            "native-probe-derived",
            "native-collection",
            "native-materialize",
            "native-ceph-source",
            "native-ceph-collection",
            "native-ceph-rbd",
            "native-cephfs",
        ]
        .map(str::to_owned)
        .into(),
        import_options: None,
    })
}
