use std::{
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Arc},
};

use crate::{
    import_analysis::ImportAnalysisMode,
    native_catalog_service::{
        build_native_catalog, CatalogBuildResult, CatalogInputPolicy, NativeCatalogRequest,
    },
};
use domain::{
    structure::{AcquisitionId, SourceCaptureRef, SourceRevisionContent},
    CaseId, DataSource, DataSourceKind, DataSourcePlatform, JobId,
};
use evidence_access::datasource_service::prepare_import_source_config_with_kind;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use structure_runtime::runs::{
    execute_native_processing, NativeProcessingError, NativeProcessingKind,
    NativeProcessingRequest, NativeProcessingResult,
};

pub(crate) fn workspace() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("meow-native-analysis-")
        .tempdir()
        .unwrap()
}

pub(crate) struct Fixture {
    pub case_root: PathBuf,
    pub evidence: PathBuf,
    pub connection: persistence_sqlite::CaseWriteSession,
    pub case_id: CaseId,
    pub source: DataSource,
    pub job: JobId,
    pub cancel: Arc<AtomicBool>,
    platform: DataSourcePlatform,
    // Drop the database connection before removing the workspace on Windows.
    _root: tempfile::TempDir,
}

impl Fixture {
    pub fn directory(platform: DataSourcePlatform) -> Self {
        let root = workspace();
        let path = root.path().join("evidence");
        std::fs::create_dir_all(&path).unwrap();
        Self::registered(root, path, DataSourceKind::LogicalDirectory, platform)
    }

    pub fn raw(path: &Path, platform: DataSourcePlatform) -> Self {
        Self::registered(workspace(), path.into(), DataSourceKind::Raw, platform)
    }

    fn registered(
        root: tempfile::TempDir,
        evidence: PathBuf,
        kind: DataSourceKind,
        platform: DataSourcePlatform,
    ) -> Self {
        let case_root = root.path().join("case");
        std::fs::create_dir_all(case_root.join("artifacts/objects")).unwrap();
        let connection =
            persistence_sqlite::CaseWriteSession::open_or_create(&case_root.join("app.db"))
                .unwrap();
        connection.run_migrations().unwrap();
        let case_id = CaseId(uuid::Uuid::new_v4().to_string());
        persistence_sqlite::test_fixtures::insert_case(
            &connection,
            &case_id.0,
            "Private native analysis",
        )
        .unwrap();
        let source = evidence_access::datasource_service::attach_data_source_with_storage(
            &connection,
            &case_id,
            "Native evidence",
            &evidence,
            kind,
            platform,
            None,
        )
        .unwrap();
        let job = JobRepo::new(&connection)
            .create(&case_id.0, "Native catalog")
            .unwrap();
        Self {
            case_root,
            evidence,
            connection,
            case_id,
            source,
            job,
            cancel: Arc::new(AtomicBool::new(false)),
            platform,
            _root: root,
        }
    }

    pub fn write(&self, path: &str, bytes: &[u8]) {
        let path = self.evidence.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    pub fn publish(&mut self) -> CatalogBuildResult {
        let input_policy = if self.source.kind == DataSourceKind::Raw {
            CatalogInputPolicy::Frozen(self.freeze())
        } else {
            CatalogInputPolicy::Observe(AcquisitionId(self.source.id.0.clone()))
        };
        let config = prepare_import_source_config_with_kind(
            self.evidence.to_str().unwrap(),
            self.platform,
            None,
            Some(self.source.kind.clone()),
        )
        .unwrap();
        build_native_catalog(NativeCatalogRequest {
            connection: &mut self.connection,
            case_id: &self.case_id,
            case_root: &self.case_root,
            source: &self.source,
            job_id: &self.job,
            import_config: config,
            input_policy,
            cancel: &self.cancel,
            deadline_unix_ms: None,
            max_workers: Some(1),
            event_sink: None,
            profiler: None,
            validate_publication: None,
        })
        .unwrap()
    }

    fn freeze(&self) -> SourceCaptureRef {
        let factory =
            evidence_access::source_runtime::open_factory(&self.evidence, &self.source.kind)
                .unwrap();
        let content = evidence_access::source_runtime::capture_source_content_factory(
            &self.evidence,
            &self.source.kind,
            &factory,
            &self.cancel,
        )
        .unwrap();
        let acquisition = AcquisitionId(self.source.id.0.clone());
        let revision = SourceRevisionRepo::new(&self.connection)
            .bind(
                &self.case_id.0,
                &self.source.id.0,
                &SourceRevisionContent::observed(
                    acquisition.clone(),
                    content.logical_size,
                    Some(content.metadata_identity()),
                ),
                false,
            )
            .unwrap();
        let control =
            persistence_source::control::open_source_db(&self.case_root, &self.source.id).unwrap();
        persistence_source::repositories::DataSourceRepo::new(&control)
            .upsert_source_local_metadata(&self.case_id, &self.source)
            .unwrap();
        evidence_access::source_runtime::persist_registered_content(&control, &revision, &content)
            .unwrap();
        SourceCaptureRef::new(revision, acquisition).unwrap()
    }

    pub fn request(
        &mut self,
        kind: NativeProcessingKind,
        analysis_mode: ImportAnalysisMode,
    ) -> NativeProcessingRequest<'_> {
        let reference = SourceRevisionRepo::new(&self.connection)
            .current(&self.case_id.0, &self.source.id.0)
            .unwrap()
            .0;
        let scope =
            source_kernel::source_runtime::acquire_published_scope(&self.case_root, &reference)
                .unwrap();
        let capture = source_kernel::source_runtime::binding_for_scope(&scope)
            .capture()
            .clone();
        NativeProcessingRequest {
            case_conn: &mut self.connection,
            case_root: &self.case_root,
            capture,
            scope,
            cancel: self.cancel.clone(),
            run_budget: source_kernel::resources::current_pool(),
            kind,
            analysis_mode,
            projection_policy: Default::default(),
            max_workers: Some(1),
            read_runtime: Default::default(),
            run_id: "private-native-analysis",
            progress: None,
        }
    }

    pub fn run(
        &mut self,
        kind: NativeProcessingKind,
        mode: ImportAnalysisMode,
    ) -> Result<NativeProcessingResult, NativeProcessingError> {
        execute_native_processing(self.request(kind, mode))
    }

    pub fn source_connection(&self) -> persistence_source::SourceReadSession {
        persistence_source::control::open_registered_source_db_read_only(
            &self.connection,
            &self.case_root,
            &self.source.id,
        )
        .unwrap()
    }
}
