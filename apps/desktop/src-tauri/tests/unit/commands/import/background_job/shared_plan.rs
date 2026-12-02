use std::sync::{atomic::AtomicBool, Arc};

use app_services::{
    case_service, cluster_service, import_analysis::ImportAnalysisMode,
    structure_run_capabilities::StructureRunCapabilityPort,
};
use domain::{
    structure::{RunState, StructureBootstrapResult, StructureInputRef, StructureSubmission},
    DataSourceKind,
};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo,
    job_repo::JobRepo,
    linux_import_set_repo::LinuxImportSetRepo,
    structure_run_input_repo::StructureRunInputRepo,
    structure_run_repo::{RunPageRequest, StructureRunRepo},
};
use structure_runtime::{
    structure_import_service::{
        publish_import_outcome, submit_structure_import, StructureImportRequest,
    },
    structure_run_service::{execute_structure_run, StructureRunExecution},
};

#[test]
fn native_lvm_collection_queues_and_finishes_its_independent_source() {
    let root = super::test_workspace();
    let images = root.path().join("images");
    std::fs::create_dir(&images).unwrap();
    let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../testdata/fixtures/public-small/lvm-native/shared-ext4");
    for index in 0..2 {
        std::io::copy(
            &mut flate2::read::GzDecoder::new(
                std::fs::File::open(fixture.join(format!("pv-{index}.raw.gz"))).unwrap(),
            ),
            &mut std::fs::File::create(images.join(format!("pv-{index}.raw"))).unwrap(),
        )
        .unwrap();
    }
    let plan = cluster_service::plan_linux_evidence_set_import(&images, None).unwrap();
    let case = case_service::create_case(root.path(), "Native LV collection", None).unwrap();
    let connection = case.connection().unwrap();
    let jobs = JobRepo::new(&connection);
    let job_id = jobs
        .create(&case.meta.id.0, "Native LV collection")
        .unwrap();
    let run = submit_structure_import(StructureImportRequest {
        connection: &connection,
        case_root: &case.case_root,
        case_id: &case.meta.id,
        job_id: &job_id,
        sources: plan.member_import_configs().unwrap(),
        evidence_set: Some(&plan),
        max_import_workers: Some(1),
        max_analysis_workers: Some(1),
        analysis_mode: ImportAnalysisMode::MetadataOnly,
    })
    .unwrap();
    assert!(jobs.start(&job_id).unwrap());
    let owner = run.run.registration.owner;
    let cancel = Arc::new(AtomicBool::new(false));
    let state = execute_structure_run(StructureRunExecution {
        connection: &connection,
        case_root: &case.case_root,
        active_case_id: &case.meta.id,
        owner: &owner,
        cancel: &cancel,
        capabilities: &StructureRunCapabilityPort::ordinary(),
    })
    .unwrap();
    assert_eq!(state, RunState::Succeeded);
    publish_import_outcome(&connection, &case.case_root, &owner, state).unwrap();
    let logical = DataSourceRepo::new(&connection)
        .find_by_case(&case.meta.id)
        .unwrap()
        .into_iter()
        .filter(|source| source.kind == DataSourceKind::LvmLogicalVolume)
        .collect::<Vec<_>>();
    assert_eq!(logical.len(), 1);
    let logical = &logical[0].id;
    assert_eq!(
        DataSourceRepo::new(&connection)
            .source_kind(logical)
            .unwrap(),
        DataSourceKind::LvmLogicalVolume
    );
    persistence_source::publication::catalog_publication::verify_registered_catalog(
        &connection,
        &case.case_root,
        &case.meta.id,
        logical,
    )
    .unwrap();
    let outputs =
        super::runtime_evidence::processing(&connection, &case.case_root, &owner, logical);
    super::runtime_evidence::assert_linux_processing(&outputs);
    let members = LinuxImportSetRepo::new(&connection)
        .find_members(&plan.import_set_id)
        .unwrap();
    assert_eq!(members.len(), 2);
    assert!(members
        .iter()
        .all(|member| matches!(member.import_state.as_str(), "ready" | "ready_metadata")));
    super::assert_job_outcome(&connection, &job_id);
}

#[test]
fn shared_plan_failure_and_cancellation_close_collection_jobs() {
    for cancelled in [false, true] {
        let root = super::test_workspace();
        let input = root.path().join("images");
        std::fs::create_dir(&input).unwrap();
        for index in 0..2 {
            std::fs::File::create(input.join(format!("member-{index}.raw")))
                .unwrap()
                .set_len(512)
                .unwrap();
        }
        let plan = cluster_service::plan_linux_evidence_set_import(&input, None).unwrap();
        let case = case_service::create_case(root.path(), "Collection admission", None).unwrap();
        let connection = case.connection().unwrap();
        let jobs = JobRepo::new(&connection);
        let job_id = jobs
            .create(&case.meta.id.0, "Collection admission")
            .unwrap();
        let run = submit_structure_import(StructureImportRequest {
            connection: &connection,
            case_root: &case.case_root,
            case_id: &case.meta.id,
            job_id: &job_id,
            sources: plan.member_import_configs().unwrap(),
            evidence_set: Some(&plan),
            max_import_workers: Some(1),
            max_analysis_workers: Some(1),
            analysis_mode: ImportAnalysisMode::MetadataOnly,
        })
        .unwrap();
        assert!(jobs.start(&job_id).unwrap());
        let submission: StructureSubmission =
            serde_json::from_value(run.run.registration.request.payload).unwrap();
        if !cancelled {
            std::fs::remove_file(&plan.members[0].source_path).unwrap();
        }
        let owner = run.run.registration.owner;
        let cancel = Arc::new(AtomicBool::new(cancelled));
        let state = execute_structure_run(StructureRunExecution {
            connection: &connection,
            case_root: &case.case_root,
            active_case_id: &case.meta.id,
            owner: &owner,
            cancel: &cancel,
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .unwrap();
        assert_eq!(
            state,
            if cancelled {
                RunState::Cancelled
            } else {
                RunState::Failed
            }
        );
        publish_import_outcome(&connection, &case.case_root, &owner, state).unwrap();
        let expected = if cancelled { "cancelled" } else { "failed" };
        assert_eq!(jobs.find_by_id(&job_id).unwrap().unwrap().status, expected);
        let members = LinuxImportSetRepo::new(&connection)
            .find_members(&plan.import_set_id)
            .unwrap();
        assert_eq!(members.len(), 2);
        assert_eq!(members[0].import_state, expected);
        let set_state: String = connection
            .query_row(
                "SELECT import_state FROM linux_import_sets WHERE id=?1",
                [&plan.import_set_id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(set_state, expected);
        if !cancelled {
            let failed_source = &submission
                .import_options
                .as_ref()
                .unwrap()
                .sources
                .iter()
                .find(|source| source.import_set.as_ref().unwrap().index == 0)
                .unwrap()
                .source_id;
            let StructureInputRef::Intake { intake } = submission
                .inputs
                .iter()
                .find(|input| input.source_id() == failed_source)
                .unwrap()
            else {
                panic!("new collection inputs require authorized intake tickets");
            };
            let result = StructureRunInputRepo::new(&connection)
                .find(&owner, &intake.ticket_id)
                .unwrap()
                .unwrap();
            assert!(matches!(
                result.result,
                StructureBootstrapResult::Failed {
                    failure: domain::structure::TargetFailure::IoUnavailable,
                    ..
                }
            ));
        }
    }
}

#[test]
fn collection_publication_rejects_unpublished_members_and_cancellation() {
    use std::io::{Read, Seek, SeekFrom, Write};
    for cancelled in [false, true] {
        let root = super::test_workspace();
        let input = root.path().join("images");
        std::fs::create_dir(&input).unwrap();
        let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../testdata/fixtures/public-small/e01/tiny.E01");
        let mut reader =
            app_services::datasource_service::open_evidence_reader(&fixture, &DataSourceKind::E01)
                .unwrap();
        let mut content = Vec::new();
        reader.read_to_end(&mut content).unwrap();
        for index in 0..2 {
            std::fs::write(input.join(format!("source-{index}.raw")), &content).unwrap();
        }
        let plan = cluster_service::plan_linux_evidence_set_import(&input, None).unwrap();
        let case = case_service::create_case(root.path(), "Collection verification", None).unwrap();
        let connection = case.connection().unwrap();
        let jobs = JobRepo::new(&connection);
        let job_id = jobs
            .create(&case.meta.id.0, "Collection verification")
            .unwrap();
        let run = submit_structure_import(StructureImportRequest {
            connection: &connection,
            case_root: &case.case_root,
            case_id: &case.meta.id,
            job_id: &job_id,
            sources: plan.member_import_configs().unwrap(),
            evidence_set: Some(&plan),
            max_import_workers: Some(1),
            max_analysis_workers: Some(1),
            analysis_mode: ImportAnalysisMode::MetadataOnly,
        })
        .unwrap();
        assert!(jobs.start(&job_id).unwrap());
        let baseline_owner = run.run.registration.owner;
        let cancel = Arc::new(AtomicBool::new(false));
        let baseline = execute_structure_run(StructureRunExecution {
            connection: &connection,
            case_root: &case.case_root,
            active_case_id: &case.meta.id,
            owner: &baseline_owner,
            cancel: &cancel,
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .unwrap();
        assert_eq!(baseline, RunState::Succeeded);
        publish_import_outcome(&connection, &case.case_root, &baseline_owner, baseline).unwrap();
        let replay_job = jobs
            .create(&case.meta.id.0, "Frozen collection verification")
            .unwrap();
        let replay = submit_structure_import(StructureImportRequest {
            connection: &connection,
            case_root: &case.case_root,
            case_id: &case.meta.id,
            job_id: &replay_job,
            sources: super::runtime_evidence::registered_inputs(&connection, &case.meta.id),
            evidence_set: None,
            max_import_workers: Some(1),
            max_analysis_workers: Some(1),
            analysis_mode: ImportAnalysisMode::MetadataOnly,
        })
        .unwrap();
        assert!(jobs.start(&replay_job).unwrap());
        let submission: StructureSubmission =
            serde_json::from_value(replay.run.registration.request.payload).unwrap();
        let changed_source = DataSourceRepo::new(&connection)
            .find_by_case(&case.meta.id)
            .unwrap()
            .into_iter()
            .find(|source| source.source_path == plan.members[0].source_path)
            .unwrap();
        {
            let path = &plan.members[0].source_path;
            let modified = path.metadata().unwrap().modified().unwrap();
            let mut changed = std::fs::File::options()
                .read(true)
                .write(true)
                .open(path)
                .unwrap();
            changed.seek(SeekFrom::End(-1)).unwrap();
            let mut byte = [0];
            changed.read_exact(&mut byte).unwrap();
            changed.seek(SeekFrom::End(-1)).unwrap();
            changed.write_all(&[byte[0] ^ 0x80]).unwrap();
            changed.sync_all().unwrap();
            changed
                .set_times(std::fs::FileTimes::new().set_modified(modified))
                .unwrap();
        }
        let owner = replay.run.registration.owner;
        let cancel = Arc::new(AtomicBool::new(cancelled));
        let state = execute_structure_run(StructureRunExecution {
            connection: &connection,
            case_root: &case.case_root,
            active_case_id: &case.meta.id,
            owner: &owner,
            cancel: &cancel,
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .unwrap();
        assert_eq!(
            state,
            if cancelled {
                RunState::Cancelled
            } else {
                RunState::Partial
            }
        );
        publish_import_outcome(&connection, &case.case_root, &owner, state).unwrap();
        assert_eq!(
            jobs.find_by_id(&replay_job).unwrap().unwrap().status,
            if cancelled { "cancelled" } else { "completed" }
        );
        assert!(submission
            .inputs
            .iter()
            .all(|input| matches!(input, StructureInputRef::Registered { .. })));
        if !cancelled {
            let activities = StructureRunRepo::new(&connection)
                .list_activities(
                    &owner.key,
                    &owner.attempt_id,
                    RunPageRequest {
                        limit: 128,
                        max_bytes: 4 * 1024 * 1024,
                        cursor: None,
                    },
                )
                .unwrap();
            assert!(activities.next_cursor.is_none());
            assert!(activities
                .entries
                .iter()
                .any(
                    |row| row.registration.definition["subject"]["capture"]["source"]["sourceId"]
                        == changed_source.id.0
                        && row.registration.activity.failure.is_some()
                ));
            let outcome = jobs.find_by_id(&replay_job).unwrap().unwrap();
            assert!(outcome.failed_count > 0);
            assert!(outcome.partial);
        }
    }
}
