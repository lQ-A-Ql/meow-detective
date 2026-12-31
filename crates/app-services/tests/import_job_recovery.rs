use app_services::cases as case_service;
use domain::structure::{RunRecoveryCode, RunRecoveryStage, RunState};
use import_core::processing::ImportAnalysisMode;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::LinuxImportSetRepo;
use persistence_sqlite::repositories::{StructureLifecycleRepo, StructureRunRepo};
use std::{path::PathBuf, process::Command};
use structure_runtime::intake::submit_import_job;
use structure_runtime::intake::ImportJobRequest;

fn plan(
    root: &std::path::Path,
) -> source_reconstruction::cluster_service::LinuxEvidenceSetImportPlan {
    source_reconstruction::cluster_service::plan_linux_evidence_set_import(
        root,
        Some("Images".into()),
    )
    .unwrap()
}

#[test]
fn multi_image_commit_recovers_original_manifest_and_replays_original_job() {
    for phase in ["before_binding", "after_commit"] {
        let parent = tempfile::tempdir().unwrap();
        let images = parent.path().join("images");
        std::fs::create_dir(&images).unwrap();
        let sample = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/fixtures/public-medium/iso/medium.iso");
        for member in ["disk01.raw", "disk02.raw"] {
            std::fs::copy(&sample, images.join(member)).unwrap();
        }
        let active = case_service::create_case(parent.path(), "Import recovery", None).unwrap();
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "import_submission_process_worker",
                "--ignored",
                "--nocapture",
            ])
            .env("FORENSICS_IMPORT_SUBMISSION_ROOT", &active.case_root)
            .env("FORENSICS_IMPORT_IMAGES", &images)
            .env("FORENSICS_IMPORT_PHASE", phase)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(73));
        let mut connection = active.write_session().unwrap();
        if phase == "after_commit" {
            let handoffs =
                persistence_sqlite::test_fixtures::manifest_handoffs(&*connection).unwrap();
            assert_eq!(handoffs.len(), 1);
            let (set, status) = handoffs.into_iter().next().unwrap();
            assert_eq!(status, "failed");
            let manifest_path = active
                .case_root
                .join("import-sets")
                .join(&set)
                .join("import-set-manifest.json");
            assert_eq!(
                std::fs::read(&manifest_path).unwrap(),
                b"conflicting manifest"
            );
            std::fs::remove_file(manifest_path).unwrap();
            case_service::open_case(&active.case_root).unwrap();
            source_reconstruction::cluster_service::validate_linux_evidence_set_manifest(
                &active.case_root,
                &set,
            )
            .unwrap();
        }
        let new_plan = plan(&images);
        let created = submit_import_job(ImportJobRequest {
            connection: &mut connection,
            root: &active.case_root,
            case_id: &active.meta.id,
            request_key: "images",
            input_sha256: &"a".repeat(64),
            sources: new_plan.member_import_configs().unwrap(),
            evidence_set: Some(&new_plan),
            analysis_mode: ImportAnalysisMode::MetadataOnly,
            max_import_workers: Some(1),
            max_analysis_workers: Some(1),
        })
        .unwrap();
        assert_eq!(created.created, phase == "before_binding");
        assert_eq!(JobRepo::new(&*connection).list_recent(10).unwrap().len(), 1);
        let sets = persistence_sqlite::test_fixtures::import_set_count(&*connection).unwrap();
        assert_eq!(sets, 1);
        let binding = StructureLifecycleRepo::new(&*connection)
            .find_request(&active.meta.id.0, "images")
            .unwrap()
            .unwrap();
        assert_eq!(
            created.run.registration.job_id.as_deref(),
            Some(binding.job_id.as_str())
        );
        let manifest = StructureLifecycleRepo::new(&*connection)
            .find_manifest(&active.meta.id.0, &binding.run_id)
            .unwrap()
            .unwrap();
        assert_eq!(manifest.status, "written");
        assert_eq!(
            LinuxImportSetRepo::new(&*connection)
                .find_members(&manifest.import_set_id)
                .unwrap()
                .len(),
            2
        );
    }
}

#[test]
#[ignore = "process exit worker"]
fn import_submission_process_worker() {
    let root = PathBuf::from(std::env::var_os("FORENSICS_IMPORT_SUBMISSION_ROOT").unwrap());
    let active = case_service::open_case(&root).unwrap();
    let mut connection = active.write_session().unwrap();
    let before = std::env::var("FORENSICS_IMPORT_PHASE").unwrap() == "before_binding";
    if before {
        persistence_sqlite::test_fixtures::exit_before_import_request_binding(&*connection, 73)
            .unwrap();
    }
    let planned = plan(&PathBuf::from(
        std::env::var_os("FORENSICS_IMPORT_IMAGES").unwrap(),
    ));
    if !before {
        let path = source_reconstruction::cluster_service::import_manifest_path(
            &root,
            &planned.import_set_id,
        )
        .unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"conflicting manifest").unwrap();
    }
    let result = submit_import_job(ImportJobRequest {
        connection: &mut connection,
        root: &root,
        case_id: &active.meta.id,
        request_key: "images",
        input_sha256: &"a".repeat(64),
        sources: planned.member_import_configs().unwrap(),
        evidence_set: Some(&planned),
        analysis_mode: ImportAnalysisMode::MetadataOnly,
        max_import_workers: Some(1),
        max_analysis_workers: Some(1),
    });
    if !before {
        // Admission was committed before manifest preparation. The returned
        // failure must belong to that accepted Run and its original Job.
        let accepted = result.expect("manifest failure follows committed admission");
        assert!(accepted.created);
        assert_eq!(accepted.run.state, RunState::Interrupted);
        let owner = &accepted.run.registration.owner;
        let failure = StructureRunRepo::new(&*connection)
            .recovery_failure(owner)
            .unwrap()
            .expect("durable preparation diagnostic");
        assert_eq!(failure.stage, RunRecoveryStage::Preparation);
        assert_eq!(failure.code, RunRecoveryCode::ManifestConflict);
        let job = domain::JobId(accepted.run.registration.job_id.unwrap());
        let stored = JobRepo::new(&*connection)
            .find_by_id(&job)
            .unwrap()
            .unwrap();
        assert_eq!(stored.status, "failed");
        std::process::exit(73);
    }
    result.unwrap();
}
