use std::path::Path;

use analysis_core::analysis_service::{
    get_file_classification_board, AnalysisServiceError, AnalysisSourceReadRuntime,
};
use domain::error::{ErrorCategory, ServiceErrorCategory};
use domain::{CaseId, CaseMeta, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance};
use persistence_sqlite::repositories::CaseRepo;
use persistence_sqlite::repositories::DataSourceRepo;

fn register_source(
    case_conn: &impl persistence_sqlite::CaseWriteAccess,
    case_id: &CaseId,
    case_root: &Path,
    source_id: &str,
    import_state: &str,
) -> DataSourceId {
    let source = DataSource {
        id: DataSourceId(source_id.to_string()),
        name: source_id.to_string(),
        kind: DataSourceKind::LogicalDirectory,
        source_path: case_root.join(source_id),
        imported_at: chrono::Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    let mut storage = persistence_source::control::source_storage(source_id, Some("windows"), None);
    storage.import_state = import_state.to_string();
    DataSourceRepo::new(case_conn)
        .insert_with_storage(case_id, &source, &storage)
        .expect("register source");

    let source_conn = persistence_source::SourceWriteSession::open_or_create(case_root, &source.id)
        .expect("create source db");
    let store = persistence_source::runtime::open_store_for_write(&source_conn)
        .expect("open source store")
        .expect("configured source store");
    persistence_source::store::seal_source_generation_with_control(
        &store,
        &source.id.0,
        "fixture",
        &"a".repeat(64),
        &std::sync::atomic::AtomicBool::new(false),
        |_, _| {},
    )
    .expect("seal source generation");
    let key = persistence_source::test_fixtures::encode_key(
        "projection",
        &[persistence_source::test_fixtures::KeyPart::Text(
            source.id.0.clone(),
        )],
    )
    .expect("encode projection key");
    let marker = persistence_source::test_fixtures::VersionedEnvelope::new(
        "source_projection_complete",
        1,
        format!("projection:{}", source.id.0),
        &source.id.0,
        1,
        source.id.0.as_bytes().to_vec(),
    );
    store
        .write_envelope(
            persistence_source::test_fixtures::KeyspaceName::Meta,
            key,
            &marker,
            persistence_source::store::PersistMode::SyncAll,
        )
        .expect("mark source projection complete");
    persistence_sqlite::repositories::SourceRevisionRepo::new(case_conn)
        .bind(
            &case_id.0,
            &source.id.0,
            &domain::structure::SourceRevisionContent::observed(
                domain::structure::AcquisitionId::new(format!("readiness-{source_id}"))
                    .expect("valid acquisition id"),
                0,
                None,
            ),
            true,
        )
        .expect("bind source revision");
    source.id
}

#[test]
fn analysis_use_cases_reject_non_ready_sources_and_open_ready_sources() {
    let case_root = tempfile::TempDir::new().expect("case root");
    let case_conn =
        persistence_sqlite::CaseWriteSession::open_or_create(&case_root.path().join("app.db"))
            .expect("open case database");
    case_conn.run_migrations().expect("run case migrations");
    let case_id = CaseId("case-analysis-readiness".to_string());
    CaseRepo::new(&case_conn)
        .create(&CaseMeta {
            id: case_id.clone(),
            name: "Analysis readiness".to_string(),
            number: None,
            examiner: None,
            notes: None,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        })
        .expect("create case");

    let pending = register_source(
        &case_conn,
        &case_id,
        case_root.path(),
        "source-pending",
        "pending",
    );
    let runtime = AnalysisSourceReadRuntime::default();
    let error = get_file_classification_board(
        &case_conn,
        case_root.path(),
        &case_id,
        &pending,
        10,
        &runtime,
    )
    .expect_err("pending source must fail closed");
    assert!(matches!(error, AnalysisServiceError::InvalidInput(_)));
    assert!(matches!(error.category(), ErrorCategory::Validation));

    let ready = register_source(
        &case_conn,
        &case_id,
        case_root.path(),
        "source-ready",
        "ready",
    );
    let _board =
        get_file_classification_board(&case_conn, case_root.path(), &case_id, &ready, 10, &runtime)
            .expect("ready source should open");
}
