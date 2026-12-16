use std::{collections::BTreeSet, path::Path, sync::atomic::AtomicBool, sync::Arc};

use app_services::import::StructureRunCapabilityPort;
use domain::{structure::RunState, CaseId, DataSourceId};
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::StructureRunRepo;
use structure_runtime::intake::submit_structure_processing;
use structure_runtime::intake::NativeProcessingSelection;
use structure_runtime::intake::StructureProcessingRequest;
use structure_runtime::runs::execute_structure_run;
use structure_runtime::runs::StructureRunExecution;

pub fn execute(
    connection: &mut persistence_sqlite::CaseWriteSession,
    root: &Path,
    case: &CaseId,
    source: &DataSourceId,
    cancel: &Arc<AtomicBool>,
) {
    let (revision, content) = persistence_sqlite::repositories::SourceRevisionRepo::new(connection)
        .current(&case.0, &source.0)
        .unwrap();
    let capture =
        domain::structure::SourceCaptureRef::new(revision, content.acquisition_id).unwrap();
    let job = JobRepo::new(connection)
        .create(&case.0, "Native source processing")
        .unwrap();
    let created = submit_structure_processing(StructureProcessingRequest {
        connection,
        case_root: root,
        capture: &capture,
        job_id: &job,
        request_key: &format!("native-processing:{}", job.0),
        selection: NativeProcessingSelection::All,
        max_analysis_workers: Some(1),
    })
    .unwrap();
    let owner = &created.run.registration.owner;
    assert_eq!(
        execute_structure_run(StructureRunExecution {
            connection,
            case_root: root,
            active_case_id: case,
            owner,
            cancel,
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .unwrap(),
        RunState::Succeeded
    );
    let page = StructureRunRepo::new(connection)
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    assert!(page.next_cursor.is_none());
    let mut operations = BTreeSet::new();
    for activity in page.entries {
        let definition: structure_runtime::structure_runtime::ActivityDefinition =
            serde_json::from_value(activity.registration.definition).unwrap();
        if definition.work.adapter_id != "native-processing" {
            continue;
        }
        assert_eq!(
            activity.registration.activity.state,
            domain::structure::ActivityState::Succeeded
        );
        assert!(activity.registration.activity.output_receipt.is_some());
        operations.insert(definition.work.operation_id);
    }
    assert_eq!(
        operations,
        BTreeSet::from([
            "process-graph".into(),
            "process-platform".into(),
            "process-artifacts".into(),
            "process-search".into(),
            "process-timeline".into(),
        ])
    );
}
