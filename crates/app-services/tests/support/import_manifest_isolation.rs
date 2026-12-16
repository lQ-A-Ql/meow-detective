use std::{
    path::PathBuf,
    sync::{atomic::AtomicBool, Arc},
};

use app_services::cases as case_service;
use app_services::import::StructureRunCapabilityPort;
use domain::{
    structure::{RunOwner, RunState, SourceCaptureRef},
    DataSourceId, DataSourceKind, DataSourcePlatform, JobId,
};
use import_core::pipeline::prepare_import_source_config_with_kind;
use import_core::processing::ImportAnalysisMode;
use persistence_sqlite::repositories::{
    JobRepo, ManifestHandoff, RunCreation, StructureLifecycleRepo, StructureRunRepo,
};
use structure_runtime::intake::submit_import_job;
use structure_runtime::intake::ImportJobRequest;
use structure_runtime::intake::StructureImportError;
use structure_runtime::runs::execute_and_publish;
use structure_runtime::runs::StructureRunExecution;

pub struct Fixture {
    pub connection: persistence_sqlite::CaseWriteSession,
    pub active: source_kernel::source_db::ActiveCase,
    pub root: tempfile::TempDir,
}

impl Fixture {
    pub fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let active = case_service::create_case(root.path(), "Manifest isolation", None).unwrap();
        let connection =
            persistence_sqlite::CaseWriteSession::open_existing(&active.db_path()).unwrap();
        Self {
            connection,
            active,
            root,
        }
    }

    pub fn sample() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/fixtures/public-medium/iso/medium.iso")
    }

    pub fn submit_single(&mut self, key: &str) -> Result<RunCreation, StructureImportError> {
        let config = prepare_import_source_config_with_kind(
            Self::sample().to_str().unwrap(),
            DataSourcePlatform::Linux,
            None,
            Some(DataSourceKind::Raw),
        )
        .unwrap();
        submit_import_job(ImportJobRequest {
            connection: &mut self.connection,
            root: &self.active.case_root,
            case_id: &self.active.meta.id,
            request_key: key,
            input_sha256: &"b".repeat(64),
            sources: vec![config],
            evidence_set: None,
            analysis_mode: ImportAnalysisMode::MetadataOnly,
            max_import_workers: Some(1),
            max_analysis_workers: Some(1),
        })
    }

    pub fn failed_collection(&mut self, mismatch: bool) -> RunOwner {
        self.failed_collection_named("failed-a", mismatch)
    }

    pub fn failed_collection_named(&mut self, key: &str, mismatch: bool) -> RunOwner {
        let images = self.root.path().join(format!("collection-images-{key}"));
        std::fs::create_dir_all(&images).unwrap();
        for name in ["a.raw", "b.raw"] {
            std::fs::copy(Self::sample(), images.join(name)).unwrap();
        }
        let plan =
            source_reconstruction::cluster_service::plan_linux_evidence_set_import(&images, None)
                .unwrap();
        let path = self.manifest_path(&plan.import_set_id);
        if mismatch {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"foreign manifest must survive").unwrap();
        } else {
            std::fs::create_dir_all(path.parent().unwrap().parent().unwrap()).unwrap();
            std::fs::write(path.parent().unwrap(), b"not a directory").unwrap();
        }
        let job = JobRepo::new(&self.connection)
            .create(&self.active.meta.id.0, "Queued manifest recovery fixture")
            .unwrap();
        let result = structure_runtime::intake::submit_structure_import(
            structure_runtime::intake::StructureImportRequest {
                connection: &mut self.connection,
                case_root: &self.active.case_root,
                case_id: &self.active.meta.id,
                job_id: &job,
                client_request_key: key,
                sources: plan.member_import_configs().unwrap(),
                evidence_set: Some(&plan),
                analysis_mode: ImportAnalysisMode::MetadataOnly,
                max_import_workers: Some(1),
                max_analysis_workers: Some(1),
            },
        );
        assert!(result.is_err());
        let binding = StructureLifecycleRepo::new(&self.connection)
            .find_request(&self.active.meta.id.0, key)
            .unwrap()
            .unwrap();
        StructureRunRepo::new(&self.connection)
            .find_by_job(&binding.job_id)
            .unwrap()
            .unwrap()
            .registration
            .owner
    }

    pub fn handoff(&self, owner: &RunOwner) -> ManifestHandoff {
        StructureLifecycleRepo::new(&self.connection)
            .find_manifest(&owner.key.case_id, &owner.key.run_id)
            .unwrap()
            .unwrap()
    }

    pub fn manifest_path(&self, set: &str) -> PathBuf {
        self.active
            .case_root
            .join("import-sets")
            .join(set)
            .join("import-set-manifest.json")
    }

    pub fn job(&self, owner: &RunOwner) -> JobId {
        JobId(
            StructureRunRepo::new(&self.connection)
                .get(&owner.key)
                .unwrap()
                .unwrap()
                .registration
                .job_id
                .unwrap(),
        )
    }

    pub fn execute_and_check_catalog(&mut self, owner: &RunOwner) {
        let cancel = Arc::new(AtomicBool::new(false));
        let state = execute_and_publish(
            StructureRunExecution {
                connection: &mut self.connection,
                case_root: &self.active.case_root,
                active_case_id: &self.active.meta.id,
                owner,
                cancel: &cancel,
                capabilities: &StructureRunCapabilityPort::ordinary(),
            },
            None,
            || {},
        )
        .unwrap();
        assert_eq!(state, RunState::Succeeded);
        assert_eq!(
            StructureRunRepo::new(&self.connection)
                .get(&owner.key)
                .unwrap()
                .unwrap()
                .state,
            RunState::Succeeded
        );
        assert_eq!(
            JobRepo::new(&self.connection)
                .find_by_id(&self.job(owner))
                .unwrap()
                .unwrap()
                .status,
            "completed"
        );
        let run = StructureRunRepo::new(&self.connection)
            .get(&owner.key)
            .unwrap()
            .unwrap();
        let source_id = run.registration.request.payload["importOptions"]["sources"][0]["sourceId"]
            .as_str()
            .unwrap();
        let source = DataSourceId(source_id.to_string());
        let (revision, content) =
            persistence_sqlite::repositories::SourceRevisionRepo::new(&self.connection)
                .current(&self.active.meta.id.0, &source.0)
                .unwrap();
        let capture = SourceCaptureRef::new(revision.clone(), content.acquisition_id).unwrap();
        let result = import_core::catalog::published_catalog_result(
            &self.connection,
            &self.active.case_root,
            &capture,
            &cancel,
        )
        .unwrap();
        let mut namespace = result
            .namespace
            .unwrap()
            .open(&self.active.case_root)
            .unwrap();
        let mut entries = Vec::new();
        let mut cursor = None;
        loop {
            let page = namespace.page(cursor.as_deref()).unwrap();
            entries.extend(page.entries);
            cursor = page.next_cursor;
            if cursor.is_none() {
                assert!(page.eof_witness.is_some());
                break;
            }
        }
        let files = entries
            .iter()
            .filter(|entry| entry.is_file())
            .collect::<Vec<_>>();
        assert_eq!(files.len(), 4);
        let scope = evidence_access::source_runtime::acquire_catalog_scope(
            &self.connection,
            &self.active.case_root,
            &revision,
        )
        .unwrap();
        let mut reader = evidence_access::file_service::SourceReadSession::open_bound(
            &self.active.case_root,
            scope,
        )
        .unwrap();
        let original = std::fs::read(Self::sample()).unwrap();
        for (path, block, length) in [
            ("README.TXT", 30, 8192),
            ("报告.TXT", 34, 4096),
            ("REPORT/SUMMARY.TXT", 31, 4096),
            ("REPORT/DATA/VALUES.BIN", 32, 2048),
        ] {
            let entry = files
                .iter()
                .find(|entry| entry.path.ends_with(path))
                .unwrap();
            let bytes = reader
                .with_context(|context| {
                    context.read_extraction_chunk_by_id(&entry.id, 0, length as u32 + 1)
                })
                .unwrap();
            assert_eq!(
                bytes,
                original[block * 2048..block * 2048 + length],
                "{path}"
            );
        }
    }
}
