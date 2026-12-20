use crate::staging::{PartitionEntry, PartitionStatus, StagingManifest};
use domain::{DataSourceId, EntryType};
use persistence_source::staging::StagingWriteAccess;
use persistence_source::store::{FileEntryRecord, ScanDirection};
use persistence_source::test_fixtures;
use persistence_source::{SourceWriteAccess, SourceWriteSession};

pub struct NativeSourceFixture {
    pub conn: SourceWriteSession,
    pub storage: persistence_source::runtime::ReadWriteSourceStorageHandle,
}

impl NativeSourceFixture {
    pub fn new(case_root: &std::path::Path, source_id: &str) -> Self {
        let id = DataSourceId(source_id.to_string());
        let conn = SourceWriteSession::open_or_create(case_root, &id).unwrap();
        persistence_source::repositories::DataSourceRepo::new(&conn)
            .upsert_source_local_metadata(
                &domain::CaseId("case-1".into()),
                &domain::DataSource {
                    id: id.clone(),
                    name: source_id.to_owned(),
                    kind: domain::DataSourceKind::E01,
                    source_path: std::path::PathBuf::from("source.E01"),
                    imported_at: "2026-01-01T00:00:00Z".parse().unwrap(),
                    provenance: domain::DataSourceProvenance::unknown(),
                },
            )
            .unwrap();
        let storage = persistence_source::runtime::open_source_for_build(&conn, &id).unwrap();
        Self { conn, storage }
    }

    pub fn catalog_records(&self) -> Vec<FileEntryRecord> {
        catalog_records(&self.conn)
    }
}

pub fn done_partition(index: usize, name: &str, file_count: u64) -> PartitionEntry {
    PartitionEntry {
        index,
        name: name.to_string(),
        fs_kind: "Ntfs".to_string(),
        output: crate::staging::PartitionOutput::Staged,
        status: PartitionStatus::Done,
        file_count,
        dir_count: 0,
        total_size: 0,
        last_path: None,
        completed_at: None,
        error: None,
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn merge_all_staging_to_main_with_catalog(
    main: &mut SourceWriteSession,
    root: &std::path::Path,
    id: &str,
    manifest: &StagingManifest,
    storage: &persistence_source::runtime::ReadWriteSourceStorageHandle,
    progress: Option<&dyn Fn(usize, usize)>,
    cancel: Option<&std::sync::atomic::AtomicBool>,
    deadline: Option<u64>,
) -> Result<crate::staging::StagingMergeStats, crate::staging::StagingError> {
    let catalog = crate::staging::catalog_merge(main, id)?;
    crate::staging::finish_enumeration(
        main, root, id, manifest, storage, progress, cancel, deadline, catalog, None,
    )
}

pub fn single_done_manifest(ds_id: &str, name: &str) -> StagingManifest {
    let mut manifest = StagingManifest::create(ds_id, "/test.E01", "E01");
    manifest.partitions.push(done_partition(0, name, 0));
    manifest
}

pub fn insert_staging_row(
    conn: &impl StagingWriteAccess,
    ds_id: &str,
    id: &str,
    parent: Option<&str>,
    name: &str,
    entry_type: EntryType,
) {
    let mut file = test_fixtures::StagingFile::new(id, ds_id, format!("/{name}"), name, entry_type);
    file.parent_id = parent.map(str::to_owned);
    test_fixtures::insert_file(conn, &file).unwrap();
}

pub fn seed_placeholder(
    main_conn: &impl SourceWriteAccess,
    ds_id: &str,
    partition_index: usize,
    name: &str,
) -> String {
    evidence_access::file_service::insert_partition_placeholder_root(
        main_conn,
        &DataSourceId(ds_id.to_string()),
        partition_index,
        name,
        "queued",
    )
    .unwrap()
    .0
}

pub fn catalog_records(conn: &impl SourceWriteAccess) -> Vec<FileEntryRecord> {
    let source_id = persistence_source::control::source_id(conn)
        .unwrap()
        .expect("source identity");
    let store = persistence_source::runtime::require_source_store_for_write(conn).unwrap();
    let catalog =
        persistence_source::store::CatalogRecordStore::from_source_store((*store).clone());
    let snapshot = catalog.read_snapshot();
    let mut cursor = None;
    let mut records = Vec::new();
    loop {
        let page = catalog
            .list_all(
                &snapshot,
                &source_id,
                cursor.as_deref(),
                ScanDirection::Forward,
                512,
            )
            .unwrap();
        records.extend(page.records);
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    records.sort_by(|left, right| left.id.cmp(&right.id));
    records
}

pub fn first_level_roots(main_conn: &impl SourceWriteAccess) -> Vec<String> {
    let mut roots = catalog_records(main_conn)
        .into_iter()
        .filter(|record| record.parent_id.is_none())
        .map(|record| record.name)
        .collect::<Vec<_>>();
    roots.sort();
    roots
}

pub fn attached_db_names(conn: &impl persistence_source::SourceReadAccess) -> Vec<String> {
    test_fixtures::source_attached_database_names(conn).unwrap()
}
