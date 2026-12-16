use std::path::PathBuf;

use analysis_core::registry_browser_service;
use app_services::{case_service, evidence_tasks};
use domain::{
    evidence_lineage::EvidenceRef,
    evidence_task::{EvidenceTaskRequest, RegistrySearchRequest},
    registry_browser::{RegistryHiveOpenRequest, RegistryHiveView},
    CaseId, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance,
};
use persistence_source::repositories::file_repo::FileRepo;
use persistence_sqlite::CaseReadAccess;

use crate::{
    events::streams::EventStreams,
    state::case_access::{require_active_case, ActiveCaseSnapshot},
    state::AppState,
};

pub(crate) struct Fixture {
    pub app: tauri::App,
    pub state: AppState,
    pub case: CaseId,
    pub root: PathBuf,
    pub file_ref: EvidenceRef,
    pub evidence: PathBuf,
    pub original: Vec<u8>,
    _temporary: tempfile::TempDir,
}

impl Fixture {
    pub fn new() -> Self {
        let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.codex-tmp/evidence-task-jobs");
        std::fs::create_dir_all(&workspace).unwrap();
        let temporary = tempfile::tempdir_in(workspace).unwrap();
        let active =
            case_service::create_case(temporary.path(), "Registry evidence task", None).unwrap();
        let root = active.case_root.clone();
        let case = active.meta.id.clone();
        let evidence_root = temporary.path().join("evidence");
        std::fs::create_dir_all(&evidence_root).unwrap();
        let evidence = evidence_root.join("SOFTWARE");
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
            "../../../testdata/fixtures/public-small/logical/Windows/System32/config/SOFTWARE",
        );
        let original = std::fs::read(fixture).unwrap();
        std::fs::write(&evidence, &original).unwrap();
        let mut connection = active.write_session().unwrap();
        let source = DataSource {
            id: DataSourceId("registry-task-source".into()),
            name: "Registry task evidence".into(),
            kind: DataSourceKind::LogicalDirectory,
            source_path: evidence_root,
            imported_at: chrono::Utc::now(),
            provenance: DataSourceProvenance::unknown(),
        };
        let mut storage =
            persistence_source::control::source_storage(&source.id.0, Some("windows"), None);
        storage.import_state = "ready".into();
        persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(&*connection)
            .insert_with_storage(&case, &source, &storage)
            .unwrap();
        let mut control =
            persistence_source::SourceWriteSession::open_or_create(&root, &source.id).unwrap();
        persistence_source::repositories::datasource_repo::DataSourceRepo::new(&control)
            .upsert_source_local_metadata(&case, &source)
            .unwrap();
        let filesystem =
            evidence_core::LogicalFsReader::open(&source.source_path, "registry").unwrap();
        evidence_access::file_service::enumerate_filesystem(&control, &source.id, &filesystem)
            .unwrap();
        crate::tests::source_fixture::seal_source(&mut connection, &mut control, &source.id)
            .unwrap();
        let entry = FileRepo::new(&control)
            .find_by_data_source(&source.id)
            .unwrap()
            .into_iter()
            .find(|entry| entry.name == "SOFTWARE")
            .unwrap();
        let global = persistence_source::control::GlobalFileId::new(source.id, entry.id).encode();
        let file_ref = evidence_access::file_service::get_file_metadata_for_case(
            &*connection,
            &root,
            &case,
            &global.0,
        )
        .unwrap()
        .evidence_ref;
        drop(connection);
        let state = AppState::default();
        state.set_test_case(Some(active));
        let mut context = tauri::generate_context!();
        context.config_mut().app.windows.clear();
        let app = tauri::Builder::default()
            .any_thread()
            .manage(EventStreams::default())
            .build(context)
            .unwrap();
        Self {
            app,
            state,
            case,
            root,
            file_ref,
            evidence,
            original,
            _temporary: temporary,
        }
    }

    pub fn connection(&self) -> persistence_sqlite::CaseWriteSession {
        source_kernel::connection::open_existing_case_db(&self.root.join("app.db")).unwrap()
    }

    pub fn open_session(&self) -> String {
        let connection = self.connection();
        registry_browser_service::open_hive(
            self.state.registry_browser(),
            &registry_browser_service::RegistryBrowserContext {
                case_conn: connection.read(),
                case_root: &self.root,
                case_id: &self.case,
                bitlocker: self.state.bitlocker_runtime(),
                preview: self.state.preview_runtime(),
            },
            RegistryHiveOpenRequest {
                file_ref: self.file_ref.clone(),
                view: RegistryHiveView::Base,
            },
        )
        .unwrap()
        .session_id
    }

    pub fn plan(
        &self,
        session_id: &str,
        query: &str,
    ) -> (ActiveCaseSnapshot, evidence_tasks::EvidenceTaskPlan) {
        let active = require_active_case(&self.state).unwrap();
        let request = EvidenceTaskRequest::RegistrySearch(RegistrySearchRequest {
            file_ref: self.file_ref.clone(),
            session_id: session_id.into(),
            query: query.into(),
        });
        let mut connection = self.connection();
        let registry =
            super::super::registry_input(&self.state, &connection, &active, &request).unwrap();
        let plan = evidence_tasks::plan(&mut connection, &self.root, &self.case, request, registry)
            .unwrap();
        assert!(plan.launch);
        (active, plan)
    }
}
