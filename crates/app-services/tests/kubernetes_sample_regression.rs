use app_services::structure_run_capabilities::StructureRunCapabilityPort;
use domain::structure::RunState;
use import_core::import_analysis::ImportAnalysisMode;
use persistence_sqlite::repositories::job_repo::JobRepo;
use source_reconstruction::cluster_service;
use std::{
    path::PathBuf,
    sync::{atomic::AtomicBool, Arc},
};
use structure_runtime::{
    structure_import_service::{
        publish_import_outcome, submit_structure_import, StructureImportRequest,
    },
    structure_run_service::{execute_structure_run, StructureRunExecution},
};

#[path = "support/kubernetes_acceptance.rs"]
mod kubernetes_acceptance;
#[path = "support/kubernetes_import_log.rs"]
mod kubernetes_import_log;
#[path = "support/native_source_processing.rs"]
mod native_source_processing;
use kubernetes_import_log::{timed_stage, KubernetesImportLogSink};

#[test]
#[ignore = "requires FORENSICS_K8S_CLUSTER_ROOT external Kubernetes E01 sample"]
fn real_kubernetes_e01_import_matches_external_identity_and_auto_analysis() {
    kubernetes_import_log::init();
    let root = PathBuf::from(std::env::var_os("FORENSICS_K8S_CLUSTER_ROOT").expect("sample root"));
    let output =
        PathBuf::from(std::env::var_os("FORENSICS_K8S_CASE_OUTPUT_ROOT").expect("case output"));
    let plan = timed_stage("plan_evidence_set", || {
        cluster_service::plan_linux_evidence_set_import(root, Some("k8s".into())).unwrap()
    });
    assert_eq!(plan.members.len(), 4);
    let active = timed_stage("create_case", || {
        app_services::case_service::create_case(&output, "k8s", Some("regression")).unwrap()
    });
    let mut conn = active.write_session().unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let shared = timed_stage("prepare_shared_sources", || {
        plan.prepare_shared_sources(&cancel).unwrap()
    });
    let configs = plan
        .member_import_configs_from_plan(shared.clone())
        .unwrap();
    let job = JobRepo::new(&*conn)
        .create(&active.meta.id.0, "Kubernetes sample import")
        .unwrap();
    let created = timed_stage("submit_structure_import", || {
        submit_structure_import(StructureImportRequest {
            connection: &mut conn,
            case_root: &active.case_root,
            case_id: &active.meta.id,
            job_id: &job,
            client_request_key: job.0.as_str(),
            sources: configs,
            evidence_set: Some(&plan),
            max_import_workers: None,
            max_analysis_workers: None,
            analysis_mode: ImportAnalysisMode::MetadataOnly,
        })
        .unwrap()
    });
    let capabilities = StructureRunCapabilityPort::ordinary()
        .with_import_events(Arc::new(KubernetesImportLogSink));
    let state = timed_stage("execute_structure_run", || {
        execute_structure_run(StructureRunExecution {
            connection: &mut conn,
            case_root: &active.case_root,
            active_case_id: &active.meta.id,
            owner: &created.run.registration.owner,
            cancel: &cancel,
            capabilities: &capabilities,
        })
        .unwrap()
    });
    assert_eq!(state, RunState::Succeeded);
    publish_import_outcome(
        &mut conn,
        &active.case_root,
        &created.run.registration.owner,
        state,
    )
    .unwrap();
    assert_eq!(
        JobRepo::new(&*conn)
            .find_by_id(&job)
            .unwrap()
            .unwrap()
            .failed_count,
        0
    );
    timed_stage("validate_registered_members", || {
        shared.validate_snapshot().unwrap();
        let members =
            persistence_sqlite::repositories::linux_import_set_repo::LinuxImportSetRepo::new(
                &*conn,
            );
        let stored = members.find_members(&plan.import_set_id).unwrap();
        assert_eq!(stored.len(), plan.members.len());
        for member in &plan.members {
            let source_id = members
                .find_member_source_id(&active.meta.id.0, &plan.import_set_id, member.member_index)
                .unwrap()
                .unwrap();
            let stored = stored
                .iter()
                .find(|record| record.member_index == member.member_index)
                .unwrap();
            assert_eq!(stored.import_state, "ready");
            assert_eq!(stored.source_kind, member.source_kind.to_string());
            assert_eq!(PathBuf::from(&stored.source_path), member.source_path);
            let revisions =
                persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
                    &*conn,
                );
            let (reference, content) = revisions.current(&active.meta.id.0, &source_id).unwrap();
            revisions.require_current(&reference).unwrap();
            let expected = shared
                .source_content(&member.source_path, &member.source_kind)
                .unwrap();
            assert_eq!(content.logical_size, expected.logical_size);
            assert_eq!(
                content.logical_sha256_status,
                domain::structure::DigestVerification::Missing
            );
            assert!(content.logical_sha256.is_none());
            let (registered, _permit) =
                evidence_access::source_runtime::content::load_registered_content(
                    &*conn,
                    &active.case_root,
                    &reference,
                )
                .unwrap();
            assert_eq!(&registered, expected);
        }
        shared.validate_snapshot().unwrap();
    });
    let sources = persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(&*conn)
        .find_by_case(&active.meta.id)
        .unwrap()
        .into_iter()
        .filter(|source| source.kind == domain::DataSourceKind::LvmLogicalVolume)
        .collect::<Vec<_>>();
    assert_eq!(sources.len(), 4);
    kubernetes_acceptance::process_and_verify(
        &mut conn,
        &active.case_root,
        &active.meta.id,
        &plan.import_set_id,
    );
}

#[test]
#[ignore = "requires FORENSICS_K8S_RETAINED_CASE_ROOT generated by the full sample regression"]
fn retained_kubernetes_case_matches_external_facts_and_auto_artifacts() {
    kubernetes_import_log::init();
    let root =
        PathBuf::from(std::env::var_os("FORENSICS_K8S_RETAINED_CASE_ROOT").expect("retained case"));
    let mut conn =
        persistence_sqlite::CaseWriteSession::open_existing(&root.join("app.db")).unwrap();
    let case = domain::CaseId(
        persistence_sqlite::repositories::case_repo::CaseRepo::new(&conn)
            .list_all()
            .unwrap()
            .first()
            .expect("retained case")
            .id
            .0
            .clone(),
    );
    let import_set =
        persistence_sqlite::test_fixtures::app_services::support::first_import_set_id(&conn)
            .unwrap();
    kubernetes_acceptance::process_and_verify(&mut conn, &root, &case, &import_set);
}
