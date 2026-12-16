use app_services::storage_recovery_service::{scan_case, RecoveryDisposition};
use domain::{DataSource, DataSourceId, DataSourceKind, DataSourceProvenance};
use persistence_source::control::record_import_target;
use persistence_source::control::ImportedSourceState;
use persistence_source::runtime::SearchProjectionMarker;
use persistence_source::store::PersistMode;
use persistence_source::store::SourceBuildLayout;
use persistence_source::store::SourceStore;
use persistence_source::test_fixtures::encode_key;
use persistence_source::test_fixtures::KeyPart;
use persistence_source::test_fixtures::KeyspaceName;
use persistence_source::test_fixtures::VersionedEnvelope;
use persistence_source::test_fixtures::WriteAction;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::StorageControlRepo;
use persistence_sqlite::repositories::StorageOperationRecord;
use persistence_sqlite::repositories::StorageOperationState;
use source_kernel::source_db::ActiveCase;

struct Fixture {
    _root: tempfile::TempDir,
    case: ActiveCase,
    source: DataSourceId,
    digest: String,
}

fn fixture(initial: &str, target: ImportedSourceState, published: bool) -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let case =
        app_services::case_service::create_case(root.path(), "Import recovery", None).unwrap();
    let source = DataSourceId("readiness-source".into());
    let data_source = DataSource {
        id: source.clone(),
        name: "Recovery source".into(),
        kind: DataSourceKind::E01,
        source_path: root.path().join("source.E01"),
        imported_at: chrono::Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    let mut storage = persistence_source::control::source_storage(&source.0, Some("linux"), None);
    storage.import_state = initial.into();
    case.with_write(|conn| -> persistence_sqlite::DbResult<_> {
        DataSourceRepo::new(conn).insert_with_storage(&case.meta.id, &data_source, &storage)
    })
    .unwrap();
    let control =
        persistence_source::SourceWriteSession::open_or_create(&case.case_root, &source).unwrap();
    record_import_target(&control, target).unwrap();
    let input_revision = persistence_source::repositories::SourceMetaRepo::new(&control)
        .read_revision(persistence_source::repositories::SEARCH_INPUT_REVISION_KEY)
        .unwrap();
    drop(control);

    let layout =
        SourceBuildLayout::for_case_source(&case.case_root, &source.0, "recovery-attempt").unwrap();
    let store = SourceStore::open(layout.build_path(), Default::default()).unwrap();
    let index_path = case
        .with_write(|conn| -> persistence_sqlite::DbResult<_> {
            persistence_source::control::registered_source_index_dir(conn, &case.case_root, &source)
        })
        .unwrap();
    let index = search::SearchIndex::create(&index_path).unwrap();
    let marker = SearchProjectionMarker {
        catalog_generation: domain::evidence_lineage::GenerationRef::new(
            domain::structure::SourceRevisionRef {
                case_id: case.meta.id.0.clone(),
                source_id: source.0.clone(),
                revision: 1,
            },
            "recovery-attempt",
        )
        .unwrap(),
        input_revision: input_revision.to_string(),
        generation: index.generation().into(),
        schema_version: index.schema_version(),
        index_path: index_path.to_string_lossy().into_owned(),
    };
    let marker = VersionedEnvelope::from_serializable(
        "search_projection_generation",
        persistence_source::runtime::SEARCH_PROJECTION_MARKER_SCHEMA_VERSION,
        "search",
        &source.0,
        1,
        &marker,
    )
    .unwrap();
    store
        .write_envelope(
            KeyspaceName::Meta,
            encode_key("search", &[KeyPart::Text(source.0.clone())]).unwrap(),
            &marker,
            PersistMode::SyncAll,
        )
        .unwrap();
    let receipt = store
        .database()
        .write_batch(
            &[WriteAction::Put {
                keyspace: KeyspaceName::Meta,
                key: b"import-complete".to_vec(),
                value: b"ready".to_vec(),
            }],
            PersistMode::SyncAll,
        )
        .unwrap();
    let digest = hex::encode(receipt.batch_digest);
    persistence_source::store::seal_source_generation_with_control(
        &store,
        &source.0,
        "recovery-attempt",
        &digest,
        &std::sync::atomic::AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    drop(store);
    if published {
        persistence_source::store::publish_source_generation(
            layout.build_path(),
            layout.published_path(),
        )
        .unwrap();
    }
    case.with_write(|conn| -> persistence_sqlite::DbResult<_> {
        StorageControlRepo::new(conn).insert_operation(&StorageOperationRecord {
            operation_id: import_core::native_catalog_service::source_import_operation_id(
                &source,
                &domain::JobId("recovery-attempt".into()),
            ),
            case_id: case.meta.id.0.clone(),
            source_id: Some(source.0.clone()),
            attempt_id: "recovery-attempt".into(),
            operation_kind: "source_import".into(),
            state: StorageOperationState::Committed,
            input_digest: None,
            expected_batch_digest: Some(digest.clone()),
            created_at: chrono::Utc::now().to_rfc3339(),
            updated_at: chrono::Utc::now().to_rfc3339(),
            last_error_code: None,
        })
    })
    .unwrap();
    Fixture {
        _root: root,
        case,
        source,
        digest,
    }
}

fn recover(fixture: &Fixture) -> RecoveryDisposition {
    let report = fixture
        .case
        .with_write(|conn| -> persistence_sqlite::DbResult<_> {
            scan_case(conn, &fixture.case.case_root, &fixture.case.meta.id.0)
                .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
        })
        .unwrap();
    assert_eq!(report.disposition, RecoveryDisposition::Ready, "{report:?}");
    report.disposition
}

fn assert_published(fixture: &Fixture, readiness: &str) {
    fixture
        .case
        .with_write(|conn| -> persistence_sqlite::DbResult<_> {
            let operation = StorageControlRepo::new(conn)
                .find_operation(
                    &import_core::native_catalog_service::source_import_operation_id(
                        &fixture.source,
                        &domain::JobId("recovery-attempt".into()),
                    ),
                )?
                .unwrap();
            assert_eq!(operation.state, StorageOperationState::Published);
            assert_eq!(
                operation.expected_batch_digest.as_deref(),
                Some(fixture.digest.as_str())
            );
            assert_eq!(
                DataSourceRepo::new(conn)
                    .find_storage(&fixture.source)?
                    .unwrap()
                    .import_state,
                readiness
            );
            Ok(())
        })
        .unwrap();
}

#[test]
fn committed_import_recovers_readiness_and_publication_together() {
    let fixture = fixture("importing", ImportedSourceState::Ready, true);
    assert_eq!(recover(&fixture), RecoveryDisposition::Ready);
    assert_published(&fixture, "ready");
    assert_eq!(recover(&fixture), RecoveryDisposition::Ready);
}

#[test]
fn committed_ready_window_recovers_without_losing_the_receipt() {
    let fixture = fixture("ready", ImportedSourceState::Ready, true);
    assert_eq!(recover(&fixture), RecoveryDisposition::Ready);
    assert_published(&fixture, "ready");
}

#[test]
fn sealed_metadata_import_recovers_the_metadata_only_state() {
    let fixture = fixture("importing", ImportedSourceState::ReadyMetadata, false);
    assert_eq!(recover(&fixture), RecoveryDisposition::Ready);
    assert_published(&fixture, "ready_metadata");
}

#[test]
fn publication_failure_rolls_back_the_source_readiness_update() {
    let fixture = fixture("importing", ImportedSourceState::Ready, true);
    fixture
        .case
        .with_write(|conn| -> persistence_sqlite::DbResult<_> {
            persistence_sqlite::test_fixtures::reject_storage_publication(&*conn)?;
            assert!(scan_case(conn, &fixture.case.case_root, &fixture.case.meta.id.0).is_err());
            assert_eq!(
                DataSourceRepo::new(conn)
                    .find_storage(&fixture.source)?
                    .unwrap()
                    .import_state,
                "importing"
            );
            assert_eq!(
                StorageControlRepo::new(conn)
                    .find_operation(
                        &import_core::native_catalog_service::source_import_operation_id(
                            &fixture.source,
                            &domain::JobId("recovery-attempt".into()),
                        )
                    )?
                    .unwrap()
                    .state,
                StorageOperationState::Committed
            );
            Ok(())
        })
        .unwrap();
}
