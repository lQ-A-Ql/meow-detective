use super::*;
use chrono::Utc;
use domain::{
    Artifact, ArtifactId, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance,
    FileEntryId,
};
use persistence_sqlite::repositories::datasource_repo::{DataSourceRepo, DataSourceStorage};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicUsize, Ordering},
    sync::Arc,
};

#[path = "artifact_family_facets.rs"]
mod family_facets;
#[path = "artifact_service/identity.rs"]
mod identity;
use crate::tests::query_identity;
#[path = "../support/query_identity_change.rs"]
mod query_identity_change;

fn in_memory_case_db() -> rusqlite::Connection {
    let conn = persistence_sqlite::connection::open_in_memory().unwrap();
    persistence_sqlite::runner::run_all(&conn).unwrap();
    let case = domain::CaseMeta {
        id: domain::CaseId("case-1".to_string()),
        name: "case".to_string(),
        number: None,
        examiner: None,
        notes: None,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    };
    persistence_sqlite::repositories::case_repo::CaseRepo::new(&conn)
        .create(&case)
        .unwrap();
    let source = domain::DataSource {
        id: DataSourceId("ds-1".to_string()),
        name: "logical".to_string(),
        kind: domain::DataSourceKind::LogicalDirectory,
        source_path: std::path::PathBuf::from("C:/fixture"),
        imported_at: Utc::now(),
        provenance: domain::DataSourceProvenance::unknown(),
    };
    persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(&conn)
        .insert(&domain::CaseId("case-1".to_string()), &source)
        .unwrap();
    conn.execute_batch("UPDATE data_sources SET import_state='ready',platform='linux'")
        .unwrap();
    query_identity::register(&conn, &case.id, &source.id).unwrap();
    conn
}

fn make_artifact(family: &str, title: &str) -> Artifact {
    Artifact {
        id: ArtifactId(uuid::Uuid::new_v4().to_string()),
        family: family.to_string(),
        title: title.to_string(),
        summary: format!("summary for {title}"),
        source_object_id: Some(FileEntryId("src-1".to_string())),
        extractor_id: None,
        extractor_version: None,
        confidence: None,
        source_attribution: None,
        created_at: Utc::now(),
        attrs: BTreeMap::new(),
    }
}

fn make_artifact_at(id: &str, created_at: &str) -> Artifact {
    let mut artifact = make_artifact("EventLog", id);
    artifact.id = ArtifactId(id.to_string());
    artifact.created_at = chrono::DateTime::parse_from_rfc3339(created_at)
        .unwrap()
        .with_timezone(&Utc);
    artifact
}

fn register_ready_source(
    case_conn: &rusqlite::Connection,
    case_root: &std::path::Path,
    source_id: &str,
) -> rusqlite::Connection {
    let source = DataSource {
        id: DataSourceId(source_id.to_string()),
        name: source_id.to_string(),
        kind: DataSourceKind::E01,
        source_path: case_root.join(format!("{source_id}.E01")),
        imported_at: Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    let mut storage = DataSourceStorage::source_db(source_id, Some("linux"), None);
    storage.import_state = "ready".to_string();
    DataSourceRepo::new(case_conn)
        .insert_with_storage(&domain::CaseId("case-1".to_string()), &source, &storage)
        .unwrap();
    query_identity::register(case_conn, &domain::CaseId("case-1".into()), &source.id).unwrap();
    let source_conn = persistence_source::control::open_source_db(case_root, &source.id).unwrap();
    DataSourceRepo::new(&source_conn)
        .upsert_source_local_metadata(&domain::CaseId("case-1".to_string()), &source)
        .unwrap();
    seal_source(&source_conn);
    source_conn
}

fn open_fixture_source(
    case_root: &std::path::Path,
    source_id: &DataSourceId,
) -> rusqlite::Connection {
    let connection = persistence_source::control::open_source_db(case_root, source_id).unwrap();
    seal_source(&connection);
    connection
}

fn seal_source(connection: &rusqlite::Connection) {
    let Some(store) = persistence_source::runtime::open_store_for_write(connection).unwrap() else {
        return;
    };
    let source_id = persistence_source::control::identity::source_id(connection)
        .unwrap()
        .unwrap();
    persistence_source::store::replace_source_generation(
        &store,
        &source_id,
        "artifact-fixture",
        &"a".repeat(64),
    )
    .unwrap();
    let key = persistence_source::store::test_fixtures::encode_key(
        "projection",
        &[persistence_source::store::test_fixtures::KeyPart::Text(
            source_id.clone(),
        )],
    )
    .unwrap();
    let marker = persistence_source::store::test_fixtures::VersionedEnvelope::new(
        "source_projection_complete",
        1,
        format!("projection:{source_id}"),
        &source_id,
        1,
        source_id.as_bytes().to_vec(),
    );
    store
        .write_envelope(
            persistence_source::store::test_fixtures::KeyspaceName::Meta,
            key,
            &marker,
            persistence_source::store::PersistMode::SyncAll,
        )
        .unwrap();
}

fn delete_native_artifact(connection: &rusqlite::Connection, artifact_id: &str) {
    let store = persistence_source::runtime::open_store_for_write(connection)
        .unwrap()
        .unwrap();
    let source_id = persistence_source::control::identity::source_id(connection)
        .unwrap()
        .unwrap();
    persistence_source::store::ArtifactRecordStore::from_source_store((*store).clone())
        .delete(
            &source_id,
            artifact_id,
            persistence_source::store::PersistMode::SyncAll,
        )
        .unwrap();
}

fn persist_fixture_artifacts(
    connection: &rusqlite::Connection,
    artifacts: &[Artifact],
    case_id: &str,
    source_id: &str,
) -> Result<(), persistence_sqlite::DbError> {
    persistence_source::repositories::artifact_repo::ArtifactRepo::new(connection)
        .insert_batch(artifacts, case_id, source_id)
}

#[test]
fn artifact_persistence_and_queries_preserve_family_data() {
    let root = tempfile::TempDir::new().unwrap();
    let conn = open_fixture_source(root.path(), &DataSourceId("ds-1".into()));
    let artifacts = vec![
        make_artifact("Prefetch", "pf-1"),
        make_artifact("Prefetch", "pf-2"),
        make_artifact("LNK", "lnk-1"),
    ];
    persist_fixture_artifacts(&conn, &artifacts, "case-1", "ds-1").unwrap();

    assert_eq!(get_artifact_rows_from_db(&conn, None).unwrap().len(), 3);
    assert_eq!(
        get_artifact_rows_from_db(&conn, Some("LNK")).unwrap().len(),
        1
    );
    assert_eq!(get_artifact_families_from_db(&conn).unwrap().len(), 2);
    let counts = get_artifact_family_counts(&conn).unwrap();
    assert_eq!(
        counts
            .iter()
            .find(|count| count.family == "Prefetch")
            .unwrap()
            .count,
        2
    );
}

#[test]
fn empty_artifact_batch_is_a_noop() {
    let root = tempfile::TempDir::new().unwrap();
    let conn = open_fixture_source(root.path(), &DataSourceId("ds-1".into()));
    persist_fixture_artifacts(&conn, &[], "case-1", "ds-1").unwrap();
    assert!(get_artifact_rows_from_db(&conn, None).unwrap().is_empty());
}

#[test]
fn case_queries_route_ready_sources_and_scope_ids() {
    let temp = tempfile::TempDir::new().unwrap();
    let case_conn = in_memory_case_db();
    let source_id = DataSourceId("ds-1".to_string());
    let source_conn = open_fixture_source(temp.path(), &source_id);
    persist_fixture_artifacts(
        &source_conn,
        &[make_artifact("LinuxBashCommand", "bash-history")],
        "case-1",
        "ds-1",
    )
    .unwrap();

    let rows = get_artifact_rows_for_case(
        &case_conn,
        temp.path(),
        &domain::CaseId("case-1".to_string()),
        None,
    )
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].id.starts_with("ds:ds-1:"));
    let reference = rows[0].evidence_ref.as_ref().unwrap();
    assert_eq!(
        reference.kind(),
        domain::evidence_lineage::EvidenceKind::Artifact
    );
    assert_eq!(reference.source().unwrap().source_id, "ds-1");
    assert_eq!(reference.source().unwrap().revision, 1);
    assert_eq!(
        rows[0].origin.as_ref().unwrap().publication,
        domain::query_page::ResultPublication::Unconfirmed
    );
    assert_eq!(rows[0].source_object_id.as_deref(), Some("ds:ds-1:src-1"));
    let case_id = domain::CaseId("case-1".to_string());
    let detail = get_artifact_row_by_id_for_case(&case_conn, temp.path(), &case_id, reference)
        .unwrap()
        .unwrap();
    assert_eq!(detail.id, rows[0].id);
    assert_eq!(detail.evidence_ref, rows[0].evidence_ref);
    assert_eq!(detail.title, rows[0].title);
    assert_eq!(detail.source_object_id, rows[0].source_object_id);
    assert!(get_artifact_row_by_id_for_case(
        &case_conn,
        temp.path(),
        &case_id,
        &domain::evidence_lineage::EvidenceRef::artifact(
            reference.generation().unwrap().clone(),
            domain::ArtifactId("missing".into()),
        )
        .unwrap()
    )
    .unwrap()
    .is_none());

    let counts = get_artifact_family_counts_for_case(
        &case_conn,
        temp.path(),
        &domain::CaseId("case-1".to_string()),
    )
    .unwrap();
    assert_eq!(counts[0].family, "LinuxBashCommand");
    assert_eq!(counts[0].count, 1);
}

#[test]
fn case_artifact_pages_merge_sources_with_stable_order_and_offsets() {
    let temp = tempfile::TempDir::new().unwrap();
    let case_conn = in_memory_case_db();
    let first_source = DataSourceId("ds-1".to_string());
    let first_conn = open_fixture_source(temp.path(), &first_source);
    let second_conn = register_ready_source(&case_conn, temp.path(), "ds-2");
    persist_fixture_artifacts(
        &first_conn,
        &[
            make_artifact_at("same-time", "2026-06-04T00:00:00Z"),
            make_artifact_at("first-old", "2026-06-01T00:00:00Z"),
        ],
        "case-1",
        "ds-1",
    )
    .unwrap();
    persist_fixture_artifacts(
        &second_conn,
        &[
            make_artifact_at("same-time", "2026-06-04T00:00:00Z"),
            make_artifact_at("second-middle", "2026-06-03T00:00:00Z"),
            make_artifact_at("second-old", "2026-06-02T00:00:00Z"),
        ],
        "case-1",
        "ds-2",
    )
    .unwrap();
    drop(first_conn);
    drop(second_conn);

    let page = get_artifact_rows_page_for_case(
        &case_conn,
        temp.path(),
        &domain::CaseId("case-1".to_string()),
        None,
        1,
        3,
    )
    .unwrap();

    assert_eq!(page.total, 5);
    assert_eq!(
        page.items
            .iter()
            .map(|row| row.id.as_str())
            .collect::<Vec<_>>(),
        vec![
            "ds:ds-2:same-time",
            "ds:ds-2:second-middle",
            "ds:ds-2:second-old",
        ]
    );

    let beyond = get_artifact_rows_page_for_case(
        &case_conn,
        temp.path(),
        &domain::CaseId("case-1".to_string()),
        None,
        5,
        10,
    )
    .unwrap();
    assert_eq!(beyond.total, 5);
    assert!(beyond.items.is_empty());
}

#[test]
fn legacy_case_artifact_rows_keep_the_existing_thousand_row_cap() {
    let temp = tempfile::TempDir::new().unwrap();
    let case_conn = in_memory_case_db();
    let source = open_fixture_source(temp.path(), &DataSourceId("ds-1".to_string()));
    let artifacts = (0..1_001)
        .map(|index| {
            make_artifact_at(
                &format!("artifact-{index:04}"),
                &format!("2026-06-01T00:{:02}:{:02}Z", (index / 60) % 60, index % 60),
            )
        })
        .collect::<Vec<_>>();
    persist_fixture_artifacts(&source, &artifacts, "case-1", "ds-1").unwrap();
    drop(source);

    let rows = get_artifact_rows_for_case(
        &case_conn,
        temp.path(),
        &domain::CaseId("case-1".to_string()),
        None,
    )
    .unwrap();

    assert_eq!(rows.len(), 1_000);
}

#[test]
fn case_artifact_cursor_rejects_new_rows_after_the_snapshot() {
    let temp = tempfile::TempDir::new().unwrap();
    let case_conn = in_memory_case_db();
    let first_source = DataSourceId("ds-1".to_string());
    let first_conn = open_fixture_source(temp.path(), &first_source);
    let second_conn = register_ready_source(&case_conn, temp.path(), "ds-2");
    persist_fixture_artifacts(
        &first_conn,
        &[
            make_artifact_at("same-a", "2026-06-04T00:00:00Z"),
            make_artifact_at("same-b", "2026-06-04T00:00:00Z"),
            make_artifact_at("old", "2026-06-01T00:00:00Z"),
        ],
        "case-1",
        "ds-1",
    )
    .unwrap();
    persist_fixture_artifacts(
        &second_conn,
        &[make_artifact_at("same-a", "2026-06-04T00:00:00Z")],
        "case-1",
        "ds-2",
    )
    .unwrap();
    drop(first_conn);
    drop(second_conn);

    let case_id = domain::CaseId("case-1".to_string());
    let first = get_artifact_rows_page_with_cursor_for_case(
        &case_conn,
        temp.path(),
        &case_id,
        Some("EventLog"),
        0,
        2,
        None,
    )
    .unwrap();
    assert_eq!(first.total, 4);
    assert_eq!(
        first
            .items
            .iter()
            .map(|row| row.id.as_str())
            .collect::<Vec<_>>(),
        vec!["ds:ds-1:same-a", "ds:ds-1:same-b"]
    );
    let cursor = first
        .next_cursor
        .expect("cursor for remaining snapshot rows");

    let second_conn = open_fixture_source(temp.path(), &DataSourceId("ds-2".to_string()));
    persist_fixture_artifacts(
        &second_conn,
        &[make_artifact_at("inserted-later", "2026-06-05T00:00:00Z")],
        "case-1",
        "ds-2",
    )
    .unwrap();
    drop(second_conn);

    let stale_append = get_artifact_rows_page_with_cursor_for_case(
        &case_conn,
        temp.path(),
        &case_id,
        Some("EventLog"),
        0,
        10,
        Some(&cursor),
    )
    .unwrap_err();
    match stale_append {
        ArtifactServiceError::InvalidInput(message) => {
            assert!(message.contains("artifact snapshot changed"));
        }
        other => panic!("expected stale cursor validation error, got {other}"),
    }

    let wrong_family = get_artifact_rows_page_with_cursor_for_case(
        &case_conn,
        temp.path(),
        &case_id,
        Some("Registry"),
        0,
        10,
        Some(&cursor),
    )
    .unwrap_err();
    assert!(matches!(
        wrong_family,
        ArtifactServiceError::InvalidInput(_)
    ));

    let mut tampered = cursor.clone().into_bytes();
    let payload_index = tampered.iter().position(|byte| *byte == b'.').unwrap() + 1;
    tampered[payload_index] = if tampered[payload_index] == b'A' {
        b'B'
    } else {
        b'A'
    };
    let tampered = String::from_utf8(tampered).unwrap();
    let error = get_artifact_rows_page_with_cursor_for_case(
        &case_conn,
        temp.path(),
        &case_id,
        Some("EventLog"),
        0,
        10,
        Some(&tampered),
    )
    .unwrap_err();
    assert!(matches!(error, ArtifactServiceError::InvalidInput(_)));

    drop(register_ready_source(&case_conn, temp.path(), "ds-3"));
    let stale = get_artifact_rows_page_with_cursor_for_case(
        &case_conn,
        temp.path(),
        &case_id,
        Some("EventLog"),
        0,
        1,
        Some(&cursor),
    )
    .unwrap_err();
    assert!(matches!(stale, ArtifactServiceError::InvalidInput(_)));
}

#[test]
fn case_artifact_cursor_rejects_offset_and_deleted_unconsumed_rows() {
    let temp = tempfile::TempDir::new().unwrap();
    let case_conn = in_memory_case_db();
    let source_id = DataSourceId("ds-1".to_string());
    let source_conn = open_fixture_source(temp.path(), &source_id);
    persist_fixture_artifacts(
        &source_conn,
        &[
            make_artifact_at("newest", "2026-06-03T00:00:00Z"),
            make_artifact_at("middle", "2026-06-02T00:00:00Z"),
            make_artifact_at("oldest", "2026-06-01T00:00:00Z"),
        ],
        "case-1",
        "ds-1",
    )
    .unwrap();
    drop(source_conn);

    let case_id = domain::CaseId("case-1".to_string());
    let first = get_artifact_rows_page_with_cursor_for_case(
        &case_conn,
        temp.path(),
        &case_id,
        Some("EventLog"),
        0,
        1,
        None,
    )
    .unwrap();
    let cursor = first.next_cursor.expect("cursor for remaining rows");

    let offset_error = get_artifact_rows_page_with_cursor_for_case(
        &case_conn,
        temp.path(),
        &case_id,
        Some("EventLog"),
        1,
        1,
        Some(&cursor),
    )
    .unwrap_err();
    assert!(matches!(
        offset_error,
        ArtifactServiceError::InvalidInput(_)
    ));

    let source_conn = open_fixture_source(temp.path(), &source_id);
    delete_native_artifact(&source_conn, "oldest");
    drop(source_conn);

    let stale = get_artifact_rows_page_with_cursor_for_case(
        &case_conn,
        temp.path(),
        &case_id,
        Some("EventLog"),
        0,
        1,
        Some(&cursor),
    )
    .unwrap_err();
    match stale {
        ArtifactServiceError::InvalidInput(message) => {
            assert!(message.contains("artifact snapshot changed"));
        }
        other => panic!("expected stale cursor validation error, got {other}"),
    }
}

#[test]
fn case_artifact_cursor_rejects_equal_count_replacement() {
    let temp = tempfile::TempDir::new().unwrap();
    let case_conn = in_memory_case_db();
    let source_id = DataSourceId("ds-1".to_string());
    let source_conn = open_fixture_source(temp.path(), &source_id);
    let mut originals = vec![
        make_artifact_at("newest", "2026-06-03T00:00:00Z"),
        make_artifact_at("middle", "2026-06-02T00:00:00Z"),
        make_artifact_at("oldest", "2026-06-01T00:00:00Z"),
    ];
    for artifact in &mut originals {
        artifact.source_object_id = Some(FileEntryId("shared-source".to_string()));
        artifact.extractor_id = Some("test.artifact".to_string());
    }
    persist_fixture_artifacts(&source_conn, &originals, "case-1", "ds-1").unwrap();
    drop(source_conn);

    let case_id = domain::CaseId("case-1".to_string());
    let first = get_artifact_rows_page_with_cursor_for_case(
        &case_conn,
        temp.path(),
        &case_id,
        Some("EventLog"),
        0,
        1,
        None,
    )
    .unwrap();
    let cursor = first.next_cursor.expect("cursor for remaining rows");

    let source_conn = open_fixture_source(temp.path(), &source_id);
    let transaction = source_conn.unchecked_transaction().unwrap();
    let repository =
        persistence_source::repositories::artifact_repo::ArtifactRepo::new(&transaction);
    assert_eq!(
        repository
            .delete_analysis_outputs_in_transaction("shared-source", "test.")
            .unwrap(),
        3
    );
    let mut replacements = vec![
        make_artifact_at("replacement-newest", "2026-06-03T00:00:00Z"),
        make_artifact_at("replacement-middle", "2026-06-02T00:00:00Z"),
        make_artifact_at("replacement-oldest", "2026-06-01T00:00:00Z"),
    ];
    for artifact in &mut replacements {
        artifact.source_object_id = Some(FileEntryId("shared-source".to_string()));
        artifact.extractor_id = Some("test.artifact".to_string());
    }
    repository
        .insert_batch_in_transaction(&replacements, "case-1", "ds-1")
        .unwrap();
    transaction.commit().unwrap();

    let stale = get_artifact_rows_page_with_cursor_for_case(
        &case_conn,
        temp.path(),
        &case_id,
        Some("EventLog"),
        0,
        1,
        Some(&cursor),
    )
    .unwrap_err();
    match stale {
        ArtifactServiceError::InvalidInput(message) => {
            assert!(message.contains("artifact snapshot changed"));
        }
        other => panic!("expected stale cursor validation error, got {other}"),
    }
}

#[test]
fn case_artifact_page_refills_each_source_across_multiple_batches() {
    let temp = tempfile::TempDir::new().unwrap();
    let case_conn = in_memory_case_db();
    let first_source = DataSourceId("ds-1".to_string());
    let first_conn = open_fixture_source(temp.path(), &first_source);
    let second_conn = register_ready_source(&case_conn, temp.path(), "ds-2");
    let first = (0..300)
        .map(|index| {
            make_artifact_at(
                &format!("first-{index:03}"),
                &format!("2026-06-01T00:{:02}:{:02}Z", index / 60, index % 60),
            )
        })
        .collect::<Vec<_>>();
    let second = (0..300)
        .map(|index| {
            make_artifact_at(
                &format!("second-{index:03}"),
                &format!("2026-06-02T00:{:02}:{:02}Z", index / 60, index % 60),
            )
        })
        .collect::<Vec<_>>();
    persist_fixture_artifacts(&first_conn, &first, "case-1", "ds-1").unwrap();
    persist_fixture_artifacts(&second_conn, &second, "case-1", "ds-2").unwrap();
    drop(first_conn);
    drop(second_conn);

    let page = get_artifact_rows_page_for_case(
        &case_conn,
        temp.path(),
        &domain::CaseId("case-1".to_string()),
        None,
        520,
        40,
    )
    .unwrap();

    assert_eq!(page.total, 600);
    assert_eq!(page.items.len(), 40);
    assert!(page.items.iter().all(|row| row.id.starts_with("ds:ds-1:")));
}

#[test]
fn case_lookup_rejects_a_file_reference_before_opening_storage() {
    let temp = tempfile::TempDir::new().unwrap();
    let error = get_artifact_row_by_id_for_case(
        &in_memory_case_db(),
        temp.path(),
        &domain::CaseId("case-1".to_string()),
        &domain::evidence_lineage::EvidenceRef::file(
            domain::evidence_lineage::GenerationRef::new(
                domain::structure::SourceRevisionRef {
                    case_id: "case-1".into(),
                    source_id: "ds-1".into(),
                    revision: 1,
                },
                "generation",
            )
            .unwrap(),
            domain::FileEntryId("file-1".into()),
        )
        .unwrap(),
    )
    .unwrap_err();
    assert!(matches!(error, ArtifactServiceError::InvalidInput(_)));
    assert!(error
        .to_string()
        .contains("artifactRef must identify an artifact"));
}
