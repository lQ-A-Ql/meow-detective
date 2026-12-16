use std::{
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Arc},
    time::Duration,
};

use analysis_plugins::plugin_loader::load_plugins_from_dirs_reporting;
use app_services::structure_run_capabilities::StructureRunCapabilityPort;
use domain::{
    analysis_query::requests::PluginRunRequest,
    structure::{RunKey, RunReference, SourceCaptureRef},
    DataSource, DataSourceId, DataSourceKind, DataSourcePlatform, DataSourceProvenance,
};
use import_core::native_catalog_service::{
    build_native_catalog, CatalogInputPolicy, NativeCatalogRequest,
};
use import_core::native_processing_service::NativeProcessingResult;
use persistence_source::analysis_results::AnalysisResult;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::RunRecord;
use persistence_sqlite::repositories::SourceCapabilityRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StructureReceiptRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use source_kernel::source_db::ActiveCase;
use source_kernel::task_runtime::TaskManager;

pub struct PluginCase {
    pub active: ActiveCase,
    pub capture: SourceCaptureRef,
    pub tasks: Arc<TaskManager>,
    pub evidence: PathBuf,
    pub capabilities: StructureRunCapabilityPort,
    _workspace: tempfile::TempDir,
    _plugins: tempfile::TempDir,
}

impl PluginCase {
    pub fn new(plugin_names: &[&str], fixture: fn(&[&str]) -> tempfile::TempDir) -> Self {
        Self::with_files(plugin_names, fixture, &[])
    }

    pub fn with_files(
        plugin_names: &[&str],
        fixture: fn(&[&str]) -> tempfile::TempDir,
        files: &[(&str, &[u8])],
    ) -> Self {
        let storage = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.codex-tmp/plugin-runtime-confirmation");
        std::fs::create_dir_all(&storage).unwrap();
        let workspace = tempfile::tempdir_in(storage).unwrap();
        let evidence_root = workspace.path().join("evidence");
        std::fs::create_dir(&evidence_root).unwrap();
        let evidence = evidence_root.join("observed.mfx");
        std::fs::write(&evidence, b"actual fixture plugin input").unwrap();
        for (relative, bytes) in files {
            let path = evidence_root.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
        let active = app_services::case_service::create_case(
            &workspace.path().join("cases"),
            "Plugin Runtime",
            None,
        )
        .unwrap();
        let mut connection = active.write_session().unwrap();
        let job = JobRepo::new(&*connection)
            .create(&active.meta.id.0, "Plugin input catalog")
            .unwrap();
        let config = import_core::import_precheck::prepare_import_source_config_from_path(
            evidence_root.to_str().unwrap(),
            DataSourcePlatform::Windows,
        )
        .unwrap();
        let source = DataSource {
            id: DataSourceId(uuid::Uuid::new_v4().to_string()),
            name: "Plugin source".into(),
            kind: DataSourceKind::LogicalDirectory,
            source_path: evidence_root,
            imported_at: chrono::Utc::now(),
            provenance: DataSourceProvenance::unknown(),
        };
        DataSourceRepo::new(&*connection)
            .insert_with_storage(
                &active.meta.id,
                &source,
                &persistence_source::control::source_storage(&source.id.0, Some("windows"), None),
            )
            .unwrap();
        build_native_catalog(NativeCatalogRequest {
            connection: &mut connection,
            case_root: &active.case_root,
            case_id: &active.meta.id,
            source: &source,
            job_id: &job,
            import_config: config,
            input_policy: CatalogInputPolicy::Observe(domain::structure::AcquisitionId(format!(
                "plugin:{}",
                source.id.0
            ))),
            cancel: &Arc::new(AtomicBool::new(false)),
            deadline_unix_ms: None,
            max_workers: Some(1),
            event_sink: None,
            profiler: None,
            validate_publication: None,
        })
        .unwrap();
        let (revision, content) = SourceRevisionRepo::new(&*connection)
            .current(&active.meta.id.0, &source.id.0)
            .unwrap();
        let capture = SourceCaptureRef::new(revision, content.acquisition_id).unwrap();
        drop(connection);
        let plugins = fixture(plugin_names);
        let report = load_plugins_from_dirs_reporting(&[plugins.path().to_owned()]);
        assert_eq!(report.plugins.len(), plugin_names.len());
        assert!(report.rejections.is_empty());
        let capabilities = StructureRunCapabilityPort::ordinary().with_plugins(report);
        Self {
            active,
            capture,
            tasks: Arc::new(TaskManager::new()),
            evidence,
            capabilities,
            _workspace: workspace,
            _plugins: plugins,
        }
    }

    pub fn source_id(&self) -> DataSourceId {
        DataSourceId(self.capture.source.source_id.clone())
    }

    pub fn request(&self, key: &str) -> PluginRunRequest {
        PluginRunRequest {
            capture: self.capture.clone(),
            client_request_key: key.into(),
        }
    }

    pub fn start(&self, key: &str) -> RunReference {
        app_services::analysis::AnalysisService::new()
            .start(
                &self.active,
                self.request(key),
                &self.tasks,
                Arc::new(self.capabilities.clone()),
            )
            .unwrap()
    }

    pub fn wait(&self, reference: &RunReference) -> RunRecord {
        let record = self.run(reference);
        let job = record.registration.job_id.unwrap();
        let outcome = self
            .tasks
            .wait_task(&job, Duration::from_secs(30))
            .expect("plugin runtime task finished");
        let record = self.run(reference);
        assert!(
            outcome.is_ok(),
            "plugin runtime worker failed: {outcome:?}; state={:?}",
            record.state,
        );
        record
    }

    pub fn run(&self, reference: &RunReference) -> RunRecord {
        StructureRunRepo::new(&*self.active.write_session().unwrap())
            .get(&RunKey {
                case_id: reference.case_id.clone(),
                run_id: reference.run_id.clone(),
            })
            .unwrap()
            .unwrap()
    }

    pub fn confirmed(&self) -> (AnalysisResult, NativeProcessingResult) {
        let connection = self.active.write_session().unwrap();
        let capability = SourceCapabilityRepo::new(&*connection)
            .get(&self.active.meta.id.0, &self.source_id().0, "artifacts")
            .unwrap()
            .unwrap();
        let receipt_id = capability.result_receipt_id.as_deref().unwrap();
        let receipt = StructureReceiptRepo::new(&*connection)
            .confirmed_snapshot(&self.active.meta.id.0, receipt_id)
            .unwrap()
            .unwrap();
        let stored = persistence_source::analysis_results::read_analysis_result(
            &self.active.case_root,
            &self.capture.source,
            receipt_id,
        )
        .unwrap();
        assert_eq!(stored.receipt, receipt);
        let result = serde_json::from_value(stored.output.clone()).unwrap();
        (stored, result)
    }
}
