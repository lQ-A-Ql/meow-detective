use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::{
    RunKey, RunOwner, RunRequestEnvelope, RunState, SourceCaptureRef, StructureGoal,
    StructureRequest, StructureResourcePolicy, StructureSubmission, TargetStatus, VersionSelection,
};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::RunRegistration;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use structure_runtime::structure_runtime::native_source_seed;
use structure_runtime::structure_runtime::register_native_ceph;
use structure_runtime::structure_runtime::register_published_catalog;
use structure_runtime::structure_runtime::registered_registry;
use structure_runtime::structure_runtime::run;
use structure_runtime::structure_runtime::source_scope_id;
use structure_runtime::structure_runtime::NativeActivityResult;
use structure_runtime::structure_runtime::NativeCephResult;
use structure_runtime::structure_runtime::RuntimeStart;

#[test]
#[ignore = "requires FORENSICS_CEPHFS_CASE_ROOT and FORENSICS_CEPHFS_SOURCE_ID for an actual published namespace"]
fn already_published_cephfs_is_readable_through_the_unified_runtime() {
    let root = PathBuf::from(
        std::env::var_os("FORENSICS_CEPHFS_CASE_ROOT")
            .expect("explicit existing CephFS case is required"),
    );
    let source_id = domain::DataSourceId(
        std::env::var("FORENSICS_CEPHFS_SOURCE_ID")
            .expect("explicit existing CephFS source is required"),
    );
    let mut connection =
        persistence_sqlite::CaseWriteSession::open_existing(&root.join("app.db")).unwrap();
    let sources = DataSourceRepo::new(&connection);
    assert_eq!(
        sources.source_kind(&source_id).unwrap(),
        domain::DataSourceKind::CephFs
    );
    let case = sources.case_id(&source_id).unwrap();
    let (source, content) = SourceRevisionRepo::new(&connection)
        .current(&case.0, &source_id.0)
        .unwrap();
    let capture = SourceCaptureRef::new(source, content.acquisition_id).unwrap();
    let policy = StructureResourcePolicy {
        bytes: 128 * 1024 * 1024,
        readers: 2,
        handles: 8,
        cpu: 1,
        io_domains: 1,
        priority: domain::structure::ReadPriority::Normal,
        deadline_unix_ms: None,
        active_work_items: 64,
        page_rows: 512,
        page_bytes: 1024 * 1024,
    };
    let request = StructureRequest {
        case_id: case.0,
        source_scope: vec![capture.clone()],
        targets: vec![],
        version_selection: VersionSelection::Current,
        goals: BTreeSet::from([StructureGoal::Inventory]),
        analysis_profiles: BTreeSet::new(),
        resource_policy: policy,
        adapter_hints: BTreeSet::new(),
    };
    let submission = StructureSubmission::from_registered(&request).unwrap();
    let run_id = format!("cephfs-acceptance-{}", uuid::Uuid::new_v4());
    let owner = RunOwner {
        key: RunKey {
            case_id: request.case_id.clone(),
            run_id: run_id.clone(),
        },
        attempt_id: uuid::Uuid::new_v4().to_string(),
        owner_id: uuid::Uuid::new_v4().to_string(),
    };
    let runs = StructureRunRepo::new(&connection);
    runs.create(&RunRegistration {
        owner: owner.clone(),
        client_request_key: run_id,
        request: RunRequestEnvelope::from_json(
            "structure-submission-v1",
            submission.fingerprint().unwrap(),
            &serde_json::to_string(&submission).unwrap(),
        )
        .unwrap(),
        engine_version: "structure-runtime/3".into(),
        policy_version: "structure-production/1".into(),
        job_id: None,
    })
    .unwrap();
    runs.transition(&owner, RunState::Queued, RunState::Running)
        .unwrap();
    let mut registry = registered_registry().unwrap();
    register_published_catalog(&mut registry).unwrap();
    register_native_ceph(&mut registry).unwrap();
    let seed =
        native_source_seed(&connection, &capture, &source_scope_id(&request).unwrap()).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let report = run(
        RuntimeStart {
            connection: &mut connection,
            case_root: &root,
            request: &request,
            registry: &registry,
            owner: &owner,
            submission: &submission,
            cancel: &cancel,
        },
        vec![seed],
        vec![],
    )
    .unwrap();
    let result = report
        .native_results
        .values()
        .find_map(|result| match result {
            NativeActivityResult::Ceph(result @ NativeCephResult::CephFs { .. }) => Some(result),
            _ => None,
        })
        .expect("the existing namespace must be verified through the CephFS operation");
    result.validate_stored(&connection, &root, &cancel).unwrap();
    assert_eq!(result.source_capture(), &capture);
    assert!(report
        .target_results
        .iter()
        .any(|result| result.status == TargetStatus::Verified
            && result.coverage.is_complete().unwrap()));
}
