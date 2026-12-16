use app_services::case_service;
use chrono::Utc;
use domain::file_catalog::FileRowsRequest;
use domain::{DataSource, DataSourceId, DataSourceKind, DataSourceProvenance, FileEntryId};
use evidence_access::file_service;
use persistence_source::store::{
    CatalogEntryType, FileEntryRecord, PersistMode, WriteBatchReceipt,
};
use persistence_source::{control as source_db, runtime::ReadWriteSourceStorageHandle};
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;

#[path = "support/fjall_projection.rs"]
mod projection_support;
#[path = "support/query_identity.rs"]
mod query_identity;

fn record(
    id: &str,
    parent_id: Option<&str>,
    name: &str,
    entry_type: CatalogEntryType,
    hidden: bool,
    system: bool,
    deleted: bool,
) -> FileEntryRecord {
    FileEntryRecord {
        id: id.to_owned(),
        parent_id: parent_id.map(str::to_owned),
        data_source_id: "browser-source".to_owned(),
        path: name.to_owned(),
        name: name.to_owned(),
        entry_type,
        size: Some(1),
        ext: Some("txt".to_owned()),
        deleted,
        hidden,
        system,
        read_only: false,
        archive: false,
        encrypted: Some(false),
        created: None,
        modified: Some(Utc::now()),
        accessed: None,
        changed: None,
        hash_sha256: None,
        partition_index: None,
        unix_mode: None,
    }
}

fn scoped(local: &str) -> String {
    source_db::GlobalFileId::new(
        DataSourceId("browser-source".to_owned()),
        FileEntryId(local.to_owned()),
    )
    .encode()
    .0
}

fn write_catalog(source: &ReadWriteSourceStorageHandle) -> WriteBatchReceipt {
    for record in [
        record(
            "root",
            None,
            "root",
            CatalogEntryType::Directory,
            false,
            false,
            false,
        ),
        record(
            "orphan",
            Some("missing-parent"),
            "orphan",
            CatalogEntryType::Directory,
            false,
            false,
            false,
        ),
        record(
            "dir",
            Some("root"),
            "dir2",
            CatalogEntryType::Directory,
            false,
            false,
            false,
        ),
        record(
            "normal",
            Some("root"),
            "file2",
            CatalogEntryType::File,
            false,
            false,
            false,
        ),
        record(
            "system-dir",
            Some("root"),
            "system directory",
            CatalogEntryType::Directory,
            false,
            true,
            false,
        ),
        record(
            "deleted-dir",
            Some("dir"),
            "historical directory",
            CatalogEntryType::Directory,
            false,
            false,
            true,
        ),
        record(
            "hidden",
            Some("root"),
            "hidden",
            CatalogEntryType::File,
            true,
            false,
            false,
        ),
        record(
            "system",
            Some("root"),
            "system",
            CatalogEntryType::File,
            false,
            true,
            false,
        ),
        record(
            "deleted",
            Some("root"),
            "deleted",
            CatalogEntryType::File,
            false,
            false,
            true,
        ),
    ] {
        source.catalog_upsert(&record, PersistMode::Buffer).unwrap();
    }
    let (keyspace, key, marker) =
        persistence_source::runtime::partition_marker::partition_projection_marker(
            "browser-source",
        )
        .unwrap();
    source
        .write_envelope(keyspace, key, &marker, PersistMode::SyncAll)
        .unwrap()
}

#[test]
fn file_browser_fjall_matches_visibility_sorting_and_orphan_root_rules() {
    let temporary = tempfile::tempdir().unwrap();
    let case = case_service::create_case(temporary.path(), "Fjall browser", None).unwrap();
    let source = DataSource {
        id: DataSourceId("browser-source".to_owned()),
        name: "Browser source".to_owned(),
        kind: DataSourceKind::LogicalDirectory,
        source_path: temporary.path().join("evidence"),
        imported_at: Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    std::fs::create_dir_all(&source.source_path).unwrap();
    case.with_write::<_, persistence_sqlite::DbError>(|connection| {
        let mut storage =
            persistence_source::control::source_storage(&source.id.0, Some("linux"), None);
        storage.import_state = "ready".to_owned();
        DataSourceRepo::new(connection).insert_with_storage(&case.meta.id, &source, &storage)?;
        query_identity::register(connection, &case.meta.id, &source.id)?;
        Ok(())
    })
    .unwrap();
    let source_conn =
        persistence_source::SourceWriteSession::open_or_create(&case.case_root, &source.id)
            .unwrap();
    persistence_source::repositories::datasource_repo::DataSourceRepo::new(&source_conn)
        .upsert_source_local_metadata(&case.meta.id, &source)
        .unwrap();

    let fjall =
        persistence_source::runtime::open_source_for_build(&source_conn, &source.id).unwrap();
    let receipt = write_catalog(&fjall);
    persistence_source::store::seal_source_generation_with_control(
        fjall.source_store(),
        &source.id.0,
        "fixture",
        &hex::encode(receipt.batch_digest),
        &std::sync::atomic::AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    drop(fjall);
    drop(source_conn);

    let incomplete_tree = case
        .with_write::<_, persistence_sqlite::DbError>(|connection| {
            file_service::get_file_tree_for_case(connection, &case.case_root, &case.meta.id, false)
                .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
        })
        .expect_err("an incomplete source projection must fail closed");
    assert!(incomplete_tree
        .to_string()
        .contains("source details are not ready"));

    let fjall =
        persistence_source::runtime::open_source_read_write(&case.case_root, &source.id.0).unwrap();
    projection_support::mark_source_projection_complete(&fjall, &source.id.0);
    drop(fjall);

    let tree = case
        .with_write::<_, persistence_sqlite::DbError>(|connection| {
            file_service::get_file_tree_for_case(connection, &case.case_root, &case.meta.id, false)
                .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
        })
        .unwrap();
    assert!(tree.iter().any(|node| node.id == scoped("orphan")));
    let root = tree.iter().find(|node| node.id == scoped("root")).unwrap();
    assert!(root.has_children);
    assert_eq!(root.expanded, Some(true));
    let children = case
        .with_write::<_, persistence_sqlite::DbError>(|connection| {
            file_service::get_file_children_for_case(
                connection,
                &case.case_root,
                &case.meta.id,
                &scoped("root"),
                0,
                50,
                false,
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
        })
        .unwrap();
    assert_eq!(children.children.len(), 1);
    assert_eq!(children.children[0].id, scoped("dir"));
    assert!(children.children[0].has_children);
    assert_eq!(children.children[0].expanded, Some(false));
    let deleted_children = case
        .with_write::<_, persistence_sqlite::DbError>(|connection| {
            file_service::get_file_children_for_case(
                connection,
                &case.case_root,
                &case.meta.id,
                &scoped("dir"),
                0,
                50,
                true,
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
        })
        .unwrap();
    assert_eq!(deleted_children.children.len(), 1);
    assert!(deleted_children.children[0].deleted);
    assert!(!deleted_children.children[0].has_children);

    let rows = case
        .with_write::<_, persistence_sqlite::DbError>(|connection| {
            file_service::get_file_rows_for_case(
                connection,
                &case.case_root,
                &case.meta.id,
                &FileRowsRequest {
                    parent_id: Some(scoped("root")),
                    limit: 20,
                    ..Default::default()
                },
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
        })
        .unwrap();
    assert_eq!(rows.total_count, 3);
    assert_eq!(rows.rows[0].id, scoped("dir"));
    assert_eq!(rows.rows[1].id, scoped("normal"));
    assert_eq!(rows.rows[2].id, scoped("deleted"));

    let empty = case
        .with_write::<_, persistence_sqlite::DbError>(|connection| {
            file_service::get_file_rows_for_case(
                connection,
                &case.case_root,
                &case.meta.id,
                &FileRowsRequest {
                    parent_id: Some(scoped("root")),
                    offset: 8_192,
                    limit: 1,
                    ..Default::default()
                },
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
        })
        .unwrap();
    assert!(empty.rows.is_empty());
    assert_eq!(empty.total_count, 3);
}
