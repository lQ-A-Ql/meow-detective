use std::{
    path::PathBuf,
    sync::{atomic::AtomicBool, Arc},
};

use domain::{structure::AcquisitionId, CaseId, DataSource, DataSourceKind, DataSourcePlatform};
use import_core::catalog::build_native_catalog;
use import_core::catalog::CatalogInputPolicy;
use import_core::catalog::NativeCatalogRequest;
use import_core::pipeline::prepare_import_source_config_with_kind;
use import_core::processing::ImportAnalysisMode;
use persistence_sqlite::repositories::JobRepo;
use structure_runtime::runs::execute_native_processing;
use structure_runtime::runs::NativeProcessingError;
use structure_runtime::runs::NativeProcessingKind;
use structure_runtime::runs::NativeProcessingRequest;
use structure_runtime::runs::NativeProcessingResult;

pub struct Fixture {
    pub conn: persistence_sqlite::CaseWriteSession,
    _root: tempfile::TempDir,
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
        let conn = persistence_sqlite::CaseWriteSession::open_or_create(&case_root.join("app.db"))
            .unwrap();
        conn.run_migrations().unwrap();
        let case_id = CaseId(uuid::Uuid::new_v4().to_string());
        persistence_sqlite::test_fixtures::insert_case(&conn, &case_id.0, "Native processing")
            .unwrap();
        Self {
            _root: root,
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
            connection: &mut self.conn,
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
        &mut self,
        kind: NativeProcessingKind,
    ) -> Result<NativeProcessingResult, NativeProcessingError> {
        execute_native_processing(self.request(kind))
    }

    pub fn request(&mut self, kind: NativeProcessingKind) -> NativeProcessingRequest<'_> {
        let reference = persistence_sqlite::repositories::SourceRevisionRepo::new(&self.conn)
            .current(&self.case_id.0, &self.source().id.0)
            .unwrap()
            .0;
        let scope =
            source_kernel::source_runtime::acquire_published_scope(&self.case_root, &reference)
                .unwrap();
        let capture = source_kernel::source_runtime::binding_for_scope(&scope)
            .capture()
            .clone();
        NativeProcessingRequest {
            case_conn: &mut self.conn,
            case_root: &self.case_root,
            capture,
            scope,
            cancel: self.cancel.clone(),
            run_budget: source_kernel::resources::current_pool(),
            kind,
            analysis_mode: ImportAnalysisMode::MetadataOnly,
            projection_policy: Default::default(),
            max_workers: None,
            read_runtime: Default::default(),
            run_id: "native-processing-test",
            progress: None,
        }
    }

    pub fn source_connection(&self) -> persistence_source::SourceReadSession {
        persistence_source::SourceReadSession::open_registered(
            &self.conn,
            &self.case_root,
            &self.source().id,
        )
        .unwrap()
    }
}
