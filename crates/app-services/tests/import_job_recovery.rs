use app_services::case_service;
use import_core::import_analysis::ImportAnalysisMode;
use persistence_sqlite::repositories::{
    job_repo::JobRepo, linux_import_set_repo::LinuxImportSetRepo,
    structure_lifecycle_repo::StructureLifecycleRepo,
};
use std::{path::PathBuf, process::Command};
use structure_runtime::structure_import_service::{submit_import_job, ImportJobRequest};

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
            let handoffs = persistence_sqlite::test_fixtures::app_services::structure::import::manifest_handoffs(&*connection).unwrap();
            assert_eq!(handoffs.len(), 1);
            let (set, status) = handoffs.into_iter().next().unwrap();
            assert_eq!(status, "prepared");
            assert!(!active
                .case_root
                .join("import-sets")
                .join(&set)
                .join("import-set-manifest.json")
                .exists());
            std::fs::remove_file(active.case_root.join("import-sets")).unwrap();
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
        let sets =
            persistence_sqlite::test_fixtures::app_services::structure::import::import_set_count(
                &*connection,
            )
            .unwrap();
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
        persistence_sqlite::test_fixtures::app_services::structure::import::exit_before_import_request_binding(&*connection, 73).unwrap();
    } else {
        std::fs::write(root.join("import-sets"), b"blocked directory").unwrap();
    }
    let planned = plan(&PathBuf::from(
        std::env::var_os("FORENSICS_IMPORT_IMAGES").unwrap(),
    ));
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
        assert!(result.is_err());
        std::process::exit(73);
    }
    result.unwrap();
}
