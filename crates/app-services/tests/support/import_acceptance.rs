use std::path::PathBuf;

use app_services::{
    cases,
    import::{ImportRequest, ImportService, ImportSettings, ImportSourceKind, ImportTask},
};
use domain::{structure::RunOwner, DataSourcePlatform};
use persistence_sqlite::repositories::{
    JobRepo, ManifestHandoff, StructureLifecycleRepo, StructureRunRepo,
};

pub struct Fixture {
    pub writer: persistence_sqlite::CaseWriteSession,
    pub active: source_kernel::source_db::ActiveCase,
    pub images: PathBuf,
    pub _root: tempfile::TempDir,
}

impl Fixture {
    pub fn new(block_manifest: bool) -> Self {
        let root = tempfile::tempdir().unwrap();
        let active = cases::create_case(root.path(), "Import acceptance", None).unwrap();
        let images = root.path().join("images");
        std::fs::create_dir(&images).unwrap();
        let sample = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/fixtures/public-medium/iso/medium.iso");
        for name in ["a.raw", "b.raw"] {
            std::fs::copy(&sample, images.join(name)).unwrap();
        }
        let plan =
            source_reconstruction::cluster_service::plan_linux_evidence_set_import(&images, None)
                .unwrap();
        assert_eq!(plan.members.len(), 2);
        assert!(plan
            .members
            .iter()
            .all(|member| matches!(member.source_kind, domain::DataSourceKind::Raw)));
        if block_manifest {
            std::fs::write(
                active.case_root.join("import-sets"),
                b"preserve blocking parent",
            )
            .unwrap();
        }
        let writer =
            persistence_sqlite::CaseWriteSession::open_existing(&active.db_path()).unwrap();
        Self {
            _root: root,
            active,
            images,
            writer,
        }
    }

    pub fn request(&self, key: &str) -> ImportRequest {
        ImportRequest {
            client_request_key: key.into(),
            source_path: self.images.to_str().unwrap().into(),
            source_kind: ImportSourceKind::LinuxEvidenceSet,
            platform: DataSourcePlatform::Linux,
            profile: None,
            settings: ImportSettings {
                analysis_mode: import_core::processing::ImportAnalysisMode::MetadataOnly,
                max_import_workers: Some(1),
                max_analysis_workers: Some(1),
            },
        }
    }

    pub fn submit(&self, request: ImportRequest) -> ImportTask {
        ImportService::new()
            .submit(&self.active, request)
            .expect("the committed request must return its original accepted Run and Job")
    }

    pub fn binding(&self, key: &str) -> (RunOwner, domain::JobId) {
        let binding = StructureLifecycleRepo::new(&self.writer)
            .find_request(&self.active.meta.id.0, key)
            .unwrap()
            .unwrap();
        let record = StructureRunRepo::new(&self.writer)
            .find_by_job(&binding.job_id)
            .unwrap()
            .unwrap();
        assert_eq!(binding.run_id, record.registration.owner.key.run_id);
        assert_eq!(
            record.registration.job_id.as_deref(),
            Some(binding.job_id.as_str())
        );
        (record.registration.owner, domain::JobId(binding.job_id))
    }

    pub fn handoff(&self, owner: &RunOwner) -> ManifestHandoff {
        StructureLifecycleRepo::new(&self.writer)
            .find_manifest(&owner.key.case_id, &owner.key.run_id)
            .unwrap()
            .unwrap()
    }

    pub fn counts(&self) -> (u64, u64, u64) {
        let (jobs, _, runs, bindings) =
            persistence_sqlite::test_fixtures::authorized_import_counts(&self.writer).unwrap();
        (jobs, runs, bindings)
    }

    pub fn assert_unpublished(&self, task: &ImportTask) {
        let record = StructureRunRepo::new(&self.writer)
            .get(&task.owner.key)
            .unwrap()
            .unwrap();
        assert_eq!(record.state, domain::structure::RunState::Interrupted);
        let failure = task
            .preparation_failure
            .as_ref()
            .expect("accepted preparation failure");
        assert_eq!(
            failure.stage,
            domain::structure::RunRecoveryStage::Preparation
        );
        assert_eq!(
            failure.code,
            domain::structure::RunRecoveryCode::ManifestConflict
        );
        assert_eq!(
            failure.message(),
            "The import manifest conflicts with existing evidence; repair it and retry this run."
        );
        assert!(failure.retryable());
        assert_eq!(
            StructureRunRepo::new(&self.writer)
                .recovery_failure(&task.owner)
                .unwrap(),
            task.preparation_failure,
        );
        assert_eq!(record.registration.owner, task.owner);
        assert_eq!(
            record.registration.job_id.as_deref(),
            Some(task.job_id.0.as_str())
        );
        let job = JobRepo::new(&self.writer)
            .find_by_id(&task.job_id)
            .unwrap()
            .unwrap();
        assert_eq!(job.status, "failed");
        assert_eq!(job.detail, failure.message());
        assert!(StructureLifecycleRepo::new(&self.writer)
            .get_publication(&task.owner)
            .unwrap()
            .is_none());
        assert!(StructureLifecycleRepo::new(&self.writer)
            .get_outcome(&task.owner)
            .unwrap()
            .is_none());
    }
}
