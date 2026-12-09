use super::*;
crate::native_source_test_support!();
use crate::file_service::{SourceReadContext, SourceReadSession};
use domain::{DataSourceId, EntryType, FileEntry, FileEntryId};
use persistence_source::repositories::file_repo::FileRepo;
use persistence_sqlite::repositories::{
    case_repo::CaseRepo,
    datasource_repo::{DataSourceRepo, DataSourceStorage},
};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::Arc;

fn setup_case_conn(case_root: &Path) -> rusqlite::Connection {
    let conn = persistence_sqlite::open_or_create(&case_root.join("app.db")).unwrap();
    persistence_sqlite::runner::run_all(&conn).unwrap();
    CaseRepo::new(&conn)
        .create(&domain::CaseMeta {
            id: domain::CaseId("case-1".into()),
            name: "Source routing".into(),
            number: None,
            examiner: None,
            notes: None,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        })
        .unwrap();
    conn
}

fn insert_data_source(conn: &rusqlite::Connection, id: &str, name: &str) {
    let case_root = persistence_sqlite::case_root_from_connection(conn)
        .unwrap()
        .unwrap();
    let source_path = case_root.join("evidence").join(id);
    std::fs::create_dir_all(&source_path).unwrap();
    let ds = domain::DataSource {
        id: DataSourceId(id.to_string()),
        name: name.to_string(),
        kind: domain::DataSourceKind::LogicalDirectory,
        source_path,
        imported_at: chrono::Utc::now(),
        provenance: domain::DataSourceProvenance::unknown(),
    };
    DataSourceRepo::new(conn)
        .insert_with_storage(
            &domain::CaseId("case-1".to_string()),
            &ds,
            &DataSourceStorage::source_db(id, Some("linux"), None),
        )
        .unwrap();
    DataSourceRepo::new(conn)
        .update_import_state(&ds.id, "ready", None)
        .unwrap();
}

fn seed_source_db(case_conn: &rusqlite::Connection, case_root: &Path, data_source_id: &str) {
    let source_id = DataSourceId(data_source_id.to_string());
    let conn = persistence_source::control::open_source_db(case_root, &source_id).unwrap();
    let case_id = domain::CaseId("case-1".into());
    let source = DataSourceRepo::new(case_conn)
        .find_by_case(&case_id)
        .unwrap()
        .into_iter()
        .find(|source| source.id == source_id)
        .unwrap();
    DataSourceRepo::new(&conn)
        .upsert_source_local_metadata(&case_id, &source)
        .unwrap();
    FileRepo::new(&conn)
        .insert_batch(&[FileEntry {
            id: FileEntryId("file-1".into()),
            parent_id: None,
            data_source_id: source_id.clone(),
            path: String::new(),
            name: "/".into(),
            entry_type: EntryType::Directory,
            size: None,
            ext: None,
            deleted: false,
            hidden: false,
            system: false,
            encrypted: false,
            read_only: false,
            archive: false,
            unix_mode: None,
            created_at: None,
            modified_at: None,
            accessed_at: None,
            changed_at: None,
            hash_sha256: None,
        }])
        .unwrap();
    let store = persistence_source::runtime::open_store_for_write(&conn)
        .unwrap()
        .unwrap();
    persistence_source::fjall::replace_source_generation(
        &store,
        data_source_id,
        "source-routing-fixture",
        &"a".repeat(64),
    )
    .unwrap();
    drop(store);
    test_support::mark_source_projection_complete(&conn, data_source_id);
    persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(case_conn)
        .bind(
            &case_id.0,
            data_source_id,
            &domain::structure::SourceRevisionContent::observed(
                domain::structure::AcquisitionId::new(data_source_id).unwrap(),
                0,
                Some(
                    crate::source_runtime::snapshot::SourceSnapshot::capture(&[source.source_path])
                        .unwrap()
                        .metadata_identity(),
                ),
            ),
            true,
        )
        .unwrap();
}

#[test]
fn tree_wraps_duplicate_local_ids_by_data_source() {
    let tmp = tempfile::TempDir::new().unwrap();
    let case_conn = setup_case_conn(tmp.path());
    insert_data_source(&case_conn, "ds-a", "Source A");
    insert_data_source(&case_conn, "ds-b", "Source B");
    seed_source_db(&case_conn, tmp.path(), "ds-a");
    seed_source_db(&case_conn, tmp.path(), "ds-b");
    let roots = get_file_tree_for_case(
        &case_conn,
        tmp.path(),
        &domain::CaseId("case-1".to_string()),
        false,
    )
    .unwrap();
    let ids = roots.into_iter().map(|node| node.id).collect::<Vec<_>>();
    assert!(ids.contains(&"ds:ds-a:file-1".to_string()));
    assert!(ids.contains(&"ds:ds-b:file-1".to_string()));
}

#[test]
#[ignore = "requires a retained PVE case with a ready derived RBD source"]
fn retained_pve_rbd_source_context_reads_analysis_candidate() {
    let case_root = std::env::var_os("FORENSICS_PVE_RBD_PREVIEW_CASE_ROOT")
        .map(std::path::PathBuf::from)
        .expect("FORENSICS_PVE_RBD_PREVIEW_CASE_ROOT must point to a retained PVE case");
    let case_conn = persistence_sqlite::connection::open_existing(&case_root.join("app.db"))
        .expect("open retained PVE case database");
    let cases = CaseRepo::new(&case_conn)
        .list_all()
        .expect("query retained PVE case");
    assert_eq!(cases.len(), 1, "retained PVE case count");
    let case_id = cases[0].id.clone();
    let source = DataSourceRepo::new(&case_conn)
        .find_by_case(&case_id)
        .expect("query retained data sources")
        .into_iter()
        .find(|source| source.kind == domain::DataSourceKind::CephRbd)
        .expect("ready derived RBD source");
    let source_conn =
        persistence_source::control::open_registered_source_db(&case_conn, &case_root, &source.id)
            .expect("open derived RBD source database");
    let file_id = source_conn
        .query_row(
            "SELECT id
             FROM file_entries
             WHERE data_source_id = ?1
               AND entry_type = 'file'
               AND (lower(path) = 'etc/passwd' OR lower(path) LIKE '%/etc/passwd')
             ORDER BY path
             LIMIT 1",
            [&source.id.0],
            |row| row.get::<_, String>(0),
        )
        .map(FileEntryId)
        .expect("find derived VM /etc/passwd");

    let reference =
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(&case_conn)
            .current(&case_id.0, &source.id.0)
            .unwrap()
            .0;
    let scope =
        crate::source_runtime::content::acquire_catalog_scope(&case_conn, &case_root, &reference)
            .unwrap();
    let mut context =
        SourceReadContext::new_bound(&source_conn, &case_conn, &case_root, scope).unwrap();
    let bytes = context
        .read_file_header_by_id(&file_id, 4 * 1024)
        .expect("read derived VM analysis candidate");
    let second_file_id = source_conn
        .query_row(
            "SELECT id
             FROM file_entries
             WHERE data_source_id = ?1
               AND entry_type = 'file'
               AND (lower(path) = 'etc/group' OR lower(path) LIKE '%/etc/group')
             ORDER BY path
             LIMIT 1",
            [&source.id.0],
            |row| row.get::<_, String>(0),
        )
        .map(FileEntryId)
        .expect("find derived VM /etc/group");
    let second_bytes = context
        .read_file_header_by_id(&second_file_id, 4 * 1024)
        .expect("read second derived VM analysis candidate");

    assert_eq!(bytes.len(), 1_019);
    assert!(!second_bytes.is_empty());
    assert_eq!(
        context.filesystem_read_metrics().filesystem_open_operations,
        1,
        "one source-bound analysis context must reuse its prepared filesystem"
    );
    let expected_sha256 = "be6b8d46d8cdb839b738efda17b7b5841a990786cc6ecc869386c266de25582d";
    assert_eq!(hex::encode(Sha256::digest(&bytes)), expected_sha256);

    let runtime = ceph_reconstruction::ceph_reconstruction::build_derived_rbd_runtime(
        &case_conn, &case_root, &case_id, &source.id,
    )
    .map(Arc::new)
    .expect("build shared derived runtime");
    let mut prepared = SourceReadSession::open_bound(&case_root, runtime.read_scope().clone())
        .unwrap()
        .configured(|context| context.with_derived_rbd_runtime(runtime))
        .unwrap();
    let prepared_bytes = prepared
        .with_context(|context| context.read_file_header_by_id(&file_id, 4 * 1024))
        .expect("read candidate through prepared runtime");
    let prepared_second_bytes = prepared
        .with_context(|context| context.read_file_header_by_id(&second_file_id, 4 * 1024))
        .expect("read second candidate through prepared runtime");

    assert_eq!(prepared_bytes, bytes);
    assert_eq!(prepared_second_bytes, second_bytes);
    assert_eq!(
        hex::encode(Sha256::digest(&prepared_bytes)),
        expected_sha256
    );
}
