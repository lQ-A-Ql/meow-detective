use std::sync::{atomic::AtomicBool, Arc};

use app_services::cases as case_service;
use app_services::import::StructureRunCapabilityPort;
use domain::{
    structure::{
        ActivityState, ConflictReason, RunState, StructureBootstrapResult, StructureGoal,
        StructureInputRef, StructureSubmission, TargetFailure, TargetStatus,
    },
    DataSourceKind,
};
use import_core::processing::ImportAnalysisMode;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::LinuxClusterQueryRepo;
use persistence_sqlite::repositories::LinuxImportSetRepo;
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::StructureRunInputRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use source_reconstruction::cluster_service;
use structure_runtime::intake::publish_import_outcome;
use structure_runtime::intake::submit_structure_import;
use structure_runtime::intake::StructureImportRequest;
use structure_runtime::runs::execute_structure_run;
use structure_runtime::runs::StructureRunExecution;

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
    let mut connection = case.write_session().unwrap();
    let job_id = JobRepo::new(&*connection)
        .create(&case.meta.id.0, "Native LV collection")
        .unwrap();
    let run = submit_structure_import(StructureImportRequest {
        connection: &mut *connection,
        case_root: &case.case_root,
        case_id: &case.meta.id,
        job_id: &job_id,
        client_request_key: &job_id.0,
        sources: plan.member_import_configs().unwrap(),
        evidence_set: Some(&plan),
        max_import_workers: Some(1),
        max_analysis_workers: Some(1),
        analysis_mode: ImportAnalysisMode::MetadataOnly,
    })
    .unwrap();
    assert!(JobRepo::new(&*connection).start(&job_id).unwrap());
    let owner = run.run.registration.owner;
    let cancel = Arc::new(AtomicBool::new(false));
    let state = execute_structure_run(StructureRunExecution {
        connection: &mut connection,
        case_root: &case.case_root,
        active_case_id: &case.meta.id,
        owner: &owner,
        cancel: &cancel,
        capabilities: &StructureRunCapabilityPort::ordinary(),
    })
    .unwrap();
    assert_eq!(state, RunState::Succeeded);
    publish_import_outcome(&mut connection, &case.case_root, &owner, state).unwrap();
    let logical = DataSourceRepo::new(&*connection)
        .find_by_case(&case.meta.id)
        .unwrap()
        .into_iter()
        .filter(|source| source.kind == DataSourceKind::LvmLogicalVolume)
        .collect::<Vec<_>>();
    assert_eq!(logical.len(), 1);
    let logical = &logical[0].id;
    assert_eq!(
        DataSourceRepo::new(&*connection)
            .source_kind(logical)
            .unwrap(),
        DataSourceKind::LvmLogicalVolume
    );
    persistence_source::publication::verify_registered_catalog(
        &*connection,
        &case.case_root,
        &case.meta.id,
        logical,
    )
    .unwrap();
    let outputs =
        super::runtime_evidence::processing(&*connection, &case.case_root, &owner, logical);
    super::runtime_evidence::assert_linux_processing(&outputs);
    let members = LinuxImportSetRepo::new(&*connection)
        .find_members(&plan.import_set_id)
        .unwrap();
    assert_eq!(members.len(), 2);
    assert!(members
        .iter()
        .all(|member| matches!(member.import_state.as_str(), "ready" | "ready_metadata")));
    super::assert_job_outcome(&*connection, &job_id);
}

#[test]
fn collection_member_failures_and_cancellation_publish_their_actual_outcomes() {
    for (removed, cancelled, expected_state) in [
        (1, false, RunState::Partial),
        (2, false, RunState::Failed),
        (0, true, RunState::Cancelled),
    ] {
        let root = super::test_workspace();
        let input = iso_collection_images(root.path());
        let plan = cluster_service::plan_linux_evidence_set_import(&input, None).unwrap();
        let case = case_service::create_case(root.path(), "Collection admission", None).unwrap();
        let mut connection = case.write_session().unwrap();
        let job_id = JobRepo::new(&*connection)
            .create(&case.meta.id.0, "Collection admission")
            .unwrap();
        let run = submit_structure_import(StructureImportRequest {
            connection: &mut *connection,
            case_root: &case.case_root,
            case_id: &case.meta.id,
            job_id: &job_id,
            client_request_key: &job_id.0,
            sources: plan.member_import_configs().unwrap(),
            evidence_set: Some(&plan),
            max_import_workers: Some(1),
            max_analysis_workers: Some(1),
            analysis_mode: ImportAnalysisMode::MetadataOnly,
        })
        .unwrap();
        assert!(JobRepo::new(&*connection).start(&job_id).unwrap());
        let submission: StructureSubmission =
            serde_json::from_value(run.run.registration.request.payload).unwrap();
        for member in plan.members.iter().take(removed) {
            std::fs::remove_file(&member.source_path).unwrap();
        }
        let owner = run.run.registration.owner;
        let cancel = Arc::new(AtomicBool::new(cancelled));
        let state = execute_structure_run(StructureRunExecution {
            connection: &mut connection,
            case_root: &case.case_root,
            active_case_id: &case.meta.id,
            owner: &owner,
            cancel: &cancel,
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .unwrap();
        assert_eq!(state, expected_state);
        publish_import_outcome(&mut connection, &case.case_root, &owner, state).unwrap();
        let outcome = JobRepo::new(&*connection)
            .find_by_id(&job_id)
            .unwrap()
            .unwrap();
        assert_eq!(
            outcome.status,
            match expected_state {
                RunState::Partial => "completed",
                RunState::Cancelled => "cancelled",
                RunState::Failed => "failed",
                _ => unreachable!(),
            }
        );
        assert_eq!(outcome.partial, expected_state == RunState::Partial);
        assert_eq!(outcome.failed_count, removed as u32);
        let members = LinuxImportSetRepo::new(&*connection)
            .find_members(&plan.import_set_id)
            .unwrap();
        assert_eq!(members.len(), 2);
        for (index, member) in members.iter().enumerate() {
            assert_eq!(
                member.import_state,
                if cancelled {
                    "cancelled"
                } else if index < removed {
                    "failed"
                } else {
                    "ready"
                }
            );
            if !cancelled && index >= removed {
                let source = domain::DataSourceId(member.data_source_id.clone().unwrap());
                persistence_source::publication::verify_registered_catalog(
                    &*connection,
                    &case.case_root,
                    &case.meta.id,
                    &source,
                )
                .unwrap();
                let outputs = super::runtime_evidence::processing(
                    &*connection,
                    &case.case_root,
                    &owner,
                    &source,
                );
                super::runtime_evidence::assert_linux_processing(&outputs);
            }
        }
        let set = LinuxClusterQueryRepo::new(&*connection)
            .import_set(&case.meta.id, &plan.import_set_id)
            .unwrap()
            .expect("registered collection outcome");
        let (set_state, ready_count, failed_count) = (set.state, set.ready_count, set.failed_count);
        assert_eq!(
            set_state,
            match expected_state {
                RunState::Partial => "partial",
                RunState::Cancelled => "cancelled",
                RunState::Failed => "failed",
                _ => unreachable!(),
            }
        );
        assert_eq!(
            ready_count,
            if cancelled { 0 } else { (2 - removed) as u32 }
        );
        assert_eq!(failed_count, removed as u32);
        for index in 0..removed {
            let failed_source = &submission
                .import_options
                .as_ref()
                .unwrap()
                .sources
                .iter()
                .find(|source| source.import_set.as_ref().unwrap().index == index as u32)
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
            let result = StructureRunInputRepo::new(&*connection)
                .find(&owner, &intake.ticket_id)
                .unwrap()
                .unwrap();
            assert!(matches!(
                result.result,
                StructureBootstrapResult::Failed {
                    failure: TargetFailure::IoUnavailable,
                    ..
                }
            ));
        }
    }
}

#[test]
fn collection_replay_rejects_changed_members_and_honors_cancellation() {
    for cancelled in [false, true] {
        let root = super::test_workspace();
        let input = iso_collection_images(root.path());
        let plan = cluster_service::plan_linux_evidence_set_import(&input, None).unwrap();
        let case = case_service::create_case(root.path(), "Collection verification", None).unwrap();
        let mut connection = case.write_session().unwrap();
        let job_id = JobRepo::new(&*connection)
            .create(&case.meta.id.0, "Collection verification")
            .unwrap();
        let run = submit_structure_import(StructureImportRequest {
            connection: &mut *connection,
            case_root: &case.case_root,
            case_id: &case.meta.id,
            job_id: &job_id,
            client_request_key: &job_id.0,
            sources: plan.member_import_configs().unwrap(),
            evidence_set: Some(&plan),
            max_import_workers: Some(1),
            max_analysis_workers: Some(1),
            analysis_mode: ImportAnalysisMode::MetadataOnly,
        })
        .unwrap();
        assert!(JobRepo::new(&*connection).start(&job_id).unwrap());
        let baseline_owner = run.run.registration.owner;
        let cancel = Arc::new(AtomicBool::new(false));
        let baseline = execute_structure_run(StructureRunExecution {
            connection: &mut connection,
            case_root: &case.case_root,
            active_case_id: &case.meta.id,
            owner: &baseline_owner,
            cancel: &cancel,
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .unwrap();
        assert_eq!(baseline, RunState::Succeeded);
        publish_import_outcome(&mut connection, &case.case_root, &baseline_owner, baseline)
            .unwrap();
        let goals = StructureRunRepo::new(&*connection)
            .goal_results(&baseline_owner.key, &baseline_owner.attempt_id)
            .unwrap();
        for goal in [StructureGoal::Inventory, StructureGoal::Analyze] {
            let results = goals
                .iter()
                .filter(|result| result.goal == goal)
                .collect::<Vec<_>>();
            assert_eq!(results.len(), 2);
            assert!(results.iter().all(|result| {
                result.status == TargetStatus::Verified && !result.evidence_ids.is_empty()
            }));
        }
        let baseline_members = LinuxImportSetRepo::new(&*connection)
            .find_members(&plan.import_set_id)
            .unwrap();
        assert_eq!(baseline_members.len(), 2);
        assert!(baseline_members
            .iter()
            .all(|member| member.import_state == "ready"));
        let replay_job = JobRepo::new(&*connection)
            .create(&case.meta.id.0, "Frozen collection verification")
            .unwrap();
        let sources = super::runtime_evidence::registered_inputs(&*connection, &case.meta.id);
        let replay = submit_structure_import(StructureImportRequest {
            connection: &mut *connection,
            case_root: &case.case_root,
            case_id: &case.meta.id,
            job_id: &replay_job,
            client_request_key: &replay_job.0,
            sources,
            evidence_set: None,
            max_import_workers: Some(1),
            max_analysis_workers: Some(1),
            analysis_mode: ImportAnalysisMode::MetadataOnly,
        })
        .unwrap();
        assert!(JobRepo::new(&*connection).start(&replay_job).unwrap());
        let submission: StructureSubmission =
            serde_json::from_value(replay.run.registration.request.payload).unwrap();
        let changed_source_id = baseline_members[0].data_source_id.as_ref().unwrap();
        let unchanged_source_id = baseline_members[1].data_source_id.as_ref().unwrap();
        {
            let path = &plan.members[0].source_path;
            let length = path.metadata().unwrap().len();
            let changed = std::fs::File::options().write(true).open(path).unwrap();
            changed.set_len(length + 512).unwrap();
            changed.sync_all().unwrap();
            assert_eq!(path.metadata().unwrap().len(), length + 512);
        }
        let owner = replay.run.registration.owner;
        let cancel = Arc::new(AtomicBool::new(cancelled));
        let state = execute_structure_run(StructureRunExecution {
            connection: &mut connection,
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
        publish_import_outcome(&mut connection, &case.case_root, &owner, state).unwrap();
        assert_eq!(
            JobRepo::new(&*connection)
                .find_by_id(&replay_job)
                .unwrap()
                .unwrap()
                .status,
            if cancelled { "cancelled" } else { "completed" }
        );
        assert!(submission
            .inputs
            .iter()
            .all(|input| matches!(input, StructureInputRef::Registered { .. })));
        if !cancelled {
            let activities = StructureRunRepo::new(&*connection)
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
            assert!(activities.entries.iter().any(|row| {
                row.registration.definition["subject"]["capture"]["source"]["sourceId"]
                    == *changed_source_id
                    && row.registration.activity.failure
                        == Some(TargetFailure::Conflicted {
                            reason: ConflictReason::InputChanged,
                        })
            }));
            assert!(activities.entries.iter().any(|row| {
                let definition = &row.registration.definition;
                definition["work"]["adapterId"] == "native-processing"
                    && definition["subject"]["capture"]["source"]["sourceId"]
                        == *unchanged_source_id
                    && row.registration.activity.state == ActivityState::Succeeded
                    && row.registration.activity.output_receipt.is_some()
            }));
            let outcome = JobRepo::new(&*connection)
                .find_by_id(&replay_job)
                .unwrap()
                .unwrap();
            assert!(outcome.failed_count > 0);
            assert!(outcome.partial);
        }
    }
}

fn iso_collection_images(workspace: &std::path::Path) -> std::path::PathBuf {
    let input = workspace.join("images");
    std::fs::create_dir(&input).unwrap();
    let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../testdata/fixtures/public-medium/iso/medium.iso");
    for index in 0..2 {
        std::fs::copy(&fixture, input.join(format!("member-{index}.raw"))).unwrap();
    }
    input
}
