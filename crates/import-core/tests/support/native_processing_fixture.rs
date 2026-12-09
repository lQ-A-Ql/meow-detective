use std::{
    path::PathBuf,
    sync::{atomic::AtomicBool, Arc},
};

use domain::{structure::AcquisitionId, CaseId, DataSource, DataSourceKind, DataSourcePlatform};
use import_core::{
    import_analysis::ImportAnalysisMode,
    import_precheck::prepare_import_source_config_with_kind,
    native_catalog_service::{build_native_catalog, CatalogInputPolicy, NativeCatalogRequest},
    native_processing_service::{
        execute_native_processing, NativeProcessingError, NativeProcessingKind,
        NativeProcessingRequest, NativeProcessingResult,
    },
};
use persistence_sqlite::repositories::{datasource_repo::DataSourceRepo, job_repo::JobRepo};

pub struct Fixture {
    pub conn: rusqlite::Connection,
    pub root: tempfile::TempDir,
    pub case_root: PathBuf,
    pub evidence: PathBuf,
    pub case_id: CaseId,
    pub source: Option<DataSource>,
    pub cancel: Arc<AtomicBool>,
}

impl Fixture {
    pub fn new() -> Self {
        let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-workspaces/native-processing");
        std::fs::create_dir_all(&parent).unwrap();
        let root = tempfile::tempdir_in(parent).unwrap();
        let case_root = root.path().join("case");
        let evidence = root.path().join("evidence");
        std::fs::create_dir_all(&case_root).unwrap();
        std::fs::create_dir_all(&evidence).unwrap();
        let conn = persistence_sqlite::open_or_create(&case_root.join("app.db")).unwrap();
        persistence_sqlite::runner::run_all(&conn).unwrap();
        let case_id = CaseId(uuid::Uuid::new_v4().to_string());
        conn.execute(
            "INSERT INTO cases(id,name) VALUES(?1,'Native processing')",
            [&case_id.0],
        )
        .unwrap();
        Self {
            root,
            case_root,
            evidence,
            conn,
            case_id,
            source: None,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn write(&self, name: &str, bytes: &[u8]) {
        let path = self.evidence.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    pub fn import(&mut self, platform: DataSourcePlatform) {
        let config = prepare_import_source_config_with_kind(
            self.evidence.to_str().unwrap(),
            platform,
            None,
            Some(DataSourceKind::LogicalDirectory),
        )
        .unwrap();
        let source = evidence_access::datasource_service::attach_data_source_with_storage(
            &self.conn,
            &self.case_id,
            "Native input",
            &self.evidence,
            DataSourceKind::LogicalDirectory,
            platform,
            None,
        )
        .unwrap();
        let job = JobRepo::new(&self.conn)
            .create(&self.case_id.0, "native_catalog")
            .unwrap();
        build_native_catalog(NativeCatalogRequest {
            connection: &self.conn,
            case_root: &self.case_root,
            case_id: &self.case_id,
            source: &source,
            job_id: &job,
            import_config: config,
            input_policy: CatalogInputPolicy::Observe(AcquisitionId(source.id.0.clone())),
            cancel: &self.cancel,
            deadline_unix_ms: None,
            max_workers: Some(1),
            event_sink: None,
            profiler: None,
            validate_publication: None,
        })
        .unwrap();
        self.source = Some(source);
    }

    pub fn source(&self) -> &DataSource {
        self.source.as_ref().unwrap()
    }

    pub fn run(
        &self,
        kind: NativeProcessingKind,
    ) -> Result<NativeProcessingResult, NativeProcessingError> {
        execute_native_processing(self.request(kind))
    }

    pub fn request(&self, kind: NativeProcessingKind) -> NativeProcessingRequest<'_> {
        let reference =
            persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
                &self.conn,
            )
            .current(&self.case_id.0, &self.source().id.0)
            .unwrap()
            .0;
        let scope = source_kernel::source_runtime::snapshot_analysis::acquire_published_scope(
            &self.case_root,
            &reference,
        )
        .unwrap();
        let capture = source_kernel::source_runtime::read_scope::binding_for_scope(&scope)
            .capture()
            .clone();
        NativeProcessingRequest {
            case_conn: &self.conn,
            case_root: &self.case_root,
            capture,
            scope,
            cancel: self.cancel.clone(),
            run_budget: source_kernel::resource_budget::current_pool(),
            kind,
            analysis_mode: ImportAnalysisMode::MetadataOnly,
            projection_policy: Default::default(),
            max_workers: None,
            read_runtime: Default::default(),
            run_id: "native-processing-test",
            progress: None,
        }
    }

    pub fn set_platform(&self, platform: DataSourcePlatform) {
        self.conn
            .execute(
                "UPDATE data_sources SET platform=?2 WHERE id=?1",
                rusqlite::params![self.source().id.0, platform.as_storage_str()],
            )
            .unwrap();
    }

    pub fn source_connection(&self) -> rusqlite::Connection {
        persistence_source::control::open_registered_source_db_read_only(
            &self.conn,
            &self.case_root,
            &self.source().id,
        )
        .unwrap()
    }

    pub fn assert_no_phase_records(&self) {
        let phase = persistence_sqlite::repositories::processing_phase_repo::DataSourceProcessingPhaseRepo::new(&self.conn);
        use persistence_sqlite::repositories::processing_phase_repo::ProcessingPhase;
        for kind in [
            ProcessingPhase::Graph,
            ProcessingPhase::Platform,
            ProcessingPhase::Artifacts,
            ProcessingPhase::Search,
            ProcessingPhase::Timeline,
        ] {
            assert!(phase.find(&self.source().id, kind).unwrap().is_none());
        }
        assert_eq!(
            DataSourceRepo::new(&self.conn)
                .find_storage(&self.source().id)
                .unwrap()
                .unwrap()
                .import_state,
            "ready"
        );
    }
}
