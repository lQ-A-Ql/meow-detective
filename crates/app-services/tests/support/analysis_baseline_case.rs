use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Arc},
};

use chrono::Utc;
use domain::{CaseId, CaseMeta, DataSource, DataSourceId, DataSourceKind, DataSourcePlatform};
use import_core::native_catalog_service::{
    build_native_catalog, CatalogInputPolicy, NativeCatalogRequest,
};
use persistence_sqlite::repositories::{
    case_repo::CaseRepo,
    datasource_repo::{DataSourceRepo, DataSourceStorage},
    job_repo::JobRepo,
};

pub struct AnalysisCase {
    pub connection: rusqlite::Connection,
    pub root: PathBuf,
    pub case_id: CaseId,
    pub source_id: DataSourceId,
}

impl AnalysisCase {
    pub fn new(root: &Path, evidence: &Path, case_id: &str) -> Self {
        std::fs::create_dir_all(root).unwrap();
        let connection = persistence_sqlite::open_or_create(&root.join("app.db")).unwrap();
        persistence_sqlite::runner::run_all(&connection).unwrap();
        let case_id = CaseId(case_id.into());
        let source_id = DataSourceId(format!("{}-source", case_id.0));
        CaseRepo::new(&connection)
            .create(&CaseMeta {
                id: case_id.clone(),
                name: "Analysis baseline".into(),
                number: None,
                examiner: None,
                notes: None,
                created_at: Utc::now(),
                updated_at: Utc::now(),
            })
            .unwrap();
        let source = DataSource {
            id: source_id.clone(),
            name: "Baseline input".into(),
            kind: DataSourceKind::LogicalDirectory,
            source_path: evidence.into(),
            imported_at: Utc::now(),
            provenance: domain::DataSourceProvenance::unknown(),
        };
        DataSourceRepo::new(&connection)
            .insert_with_storage(
                &case_id,
                &source,
                &DataSourceStorage::source_db(&source_id.0, Some("linux"), None),
            )
            .unwrap();
        let config = import_core::import_precheck::prepare_import_source_config_with_kind(
            evidence.to_str().unwrap(),
            DataSourcePlatform::Linux,
            None,
            Some(DataSourceKind::LogicalDirectory),
        )
        .unwrap();
        let job = JobRepo::new(&connection)
            .create(&case_id.0, "Baseline catalog")
            .unwrap();
        build_native_catalog(NativeCatalogRequest {
            connection: &connection,
            case_root: root,
            case_id: &case_id,
            source: &source,
            job_id: &job,
            import_config: config,
            input_policy: CatalogInputPolicy::Observe(domain::structure::AcquisitionId(
                source_id.0.clone(),
            )),
            cancel: &Arc::new(AtomicBool::new(false)),
            deadline_unix_ms: None,
            max_workers: Some(1),
            event_sink: None,
            profiler: None,
            validate_publication: None,
        })
        .unwrap();
        Self {
            connection,
            root: root.into(),
            case_id,
            source_id,
        }
    }

    pub fn generations(&self) -> BTreeSet<String> {
        std::fs::read_dir(persistence_source::control::paths::source_dir(
            &self.root,
            &self.source_id,
        ))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_str().unwrap().to_owned())
        .filter(|name| name.starts_with("source.fjall"))
        .collect()
    }
}

pub fn workspace() -> tempfile::TempDir {
    let scratch = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.codex-tmp/encapsulation-implementation/analysis-baseline");
    std::fs::create_dir_all(&scratch).unwrap();
    let directory = tempfile::tempdir_in(scratch).unwrap();
    let evidence = directory.path().join("evidence/home/investigator");
    std::fs::create_dir_all(&evidence).unwrap();
    std::fs::write(evidence.join(".bash_history"), b"pwd\nls -la\n").unwrap();
    directory
}
