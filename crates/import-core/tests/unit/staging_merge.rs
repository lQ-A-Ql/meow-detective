use super::staging_support::{
    attached_db_names, done_partition, merge_all_staging_to_main_with_catalog, NativeSourceFixture,
};
use crate::staging::{
    get_staging_meta, open_partition_staging, set_staging_meta, StagingError, StagingManifest,
};
use domain::EntryType;
use persistence_source::test_fixtures;
use persistence_source::test_fixtures::StagingFile;

#[test]
fn mixed_direct_and_staged_partitions_share_one_session_and_keep_their_roots() {
    use super::staging_support::{insert_staging_row, seed_placeholder};
    use crate::staging::{PartitionOutput, PartitionStatus};
    use std::sync::atomic::AtomicBool;
    let temp = tempfile::tempdir().unwrap();
    let id = "mixed";
    let mut source = NativeSourceFixture::new(temp.path(), id);
    let path = temp.path().join("volume.raw");
    std::fs::write(&path, crate::tests::ntfs_fixture::image(96)).unwrap();
    let cancel = AtomicBool::new(false);
    let mut manifest = StagingManifest::create(id, "volume.raw", "Raw");
    let roots = (0..4)
        .map(|index| seed_placeholder(&source.conn, id, index, "pending"))
        .collect::<Vec<_>>();
    let mut writer = crate::staging::catalog_merge(&source.conn, id)
        .unwrap()
        .initial_build();
    for index in [0, 2] {
        let reader = evidence_core::RawImageReader::open(&path).unwrap();
        let prepared =
            crate::parallel_enum::from_reader(Box::new(reader), index, &cancel, None).unwrap();
        let merged_rows = prepared
            .append(&mut writer, id, "NTFS", &cancel, None)
            .unwrap();
        let mut partition = done_partition(index as usize, "NTFS", 81);
        partition.output = PartitionOutput::Direct {
            merged_rows,
            directory_index_failures: 0,
        };
        partition.status = PartitionStatus::Running;
        manifest.partitions.push(partition);
    }
    let stage = open_partition_staging(temp.path(), id, 1).unwrap();
    insert_staging_row(&stage, id, "a", Some("z"), "folder", EntryType::Directory);
    insert_staging_row(&stage, id, "z", None, "EFI", EntryType::Directory);
    set_staging_meta(&stage, "merged", "previous-build").unwrap();
    drop(stage);
    manifest.partitions.push(done_partition(1, "FAT32", 0));
    let mut metadata = done_partition(3, "locked", 0);
    metadata.output = PartitionOutput::Metadata;
    manifest.partitions.push(metadata);
    let result = crate::staging::finish_enumeration(
        &mut source.conn,
        temp.path(),
        id,
        &manifest,
        &source.storage,
        None,
        Some(&cancel),
        None,
        writer,
        None,
    )
    .unwrap();
    assert_eq!(result.merged_rows, 164);
    let rows = source.catalog_records();
    assert_eq!(rows.len(), 168);
    for (index, root) in roots.iter().enumerate() {
        let record = rows.iter().find(|r| r.id == *root).unwrap();
        assert_eq!(record.parent_id, None);
        assert_eq!(record.path.is_empty(), index != 3);
        assert_eq!(
            crate::staging::staging_db_path(temp.path(), id, index).exists(),
            index == 1
        );
    }
    for index in [0, 2] {
        let file = rows
            .iter()
            .find(|r| r.id == format!("mft:{index}:95"))
            .unwrap();
        assert_eq!(file.parent_id.as_ref(), Some(&roots[index]));
    }
    let catalog = persistence_source::store::CatalogRecordStore::from_read_handle(
        &persistence_source::runtime::require_source_store(&source.conn).unwrap(),
    );
    let view = catalog.read_snapshot();
    assert_eq!(catalog.count(&view, Some(id)).unwrap(), 168);
    assert_eq!(catalog.file_count(&view, id).unwrap(), 162);
    assert!(catalog
        .list_orphan_directories(
            &view,
            id,
            None,
            persistence_source::store::ScanDirection::Forward,
            1,
        )
        .unwrap()
        .records
        .is_empty());
}

#[test]
fn staging_merge_honors_cancellation_before_writing() {
    let tmp = tempfile::TempDir::new().unwrap();
    let mut source = NativeSourceFixture::new(tmp.path(), "ds-cancel");
    let mut manifest = StagingManifest::create("ds-cancel", "/test.E01", "E01");
    manifest.partitions.push(done_partition(0, "P0", 1));
    let cancelled = std::sync::atomic::AtomicBool::new(true);

    let error = match merge_all_staging_to_main_with_catalog(
        &mut source.conn,
        tmp.path(),
        "ds-cancel",
        &manifest,
        &source.storage,
        None,
        Some(&cancelled),
        None,
    ) {
        Ok(_) => panic!("cancelled merge unexpectedly succeeded"),
        Err(error) => error,
    };

    assert!(matches!(error, StagingError::Cancelled));
    assert!(source.catalog_records().is_empty());
}

#[test]
fn staging_merge_combines_two_partitions_and_reports_progress() {
    let tmp = tempfile::TempDir::new().unwrap();
    let ds_id = "ds-two-part";
    let mut source = NativeSourceFixture::new(tmp.path(), ds_id);

    for (partition, rows) in [(0, 3), (1, 2)] {
        let staging = open_partition_staging(tmp.path(), ds_id, partition).unwrap();
        for row in 0..rows {
            test_fixtures::insert_file(
                &staging,
                &StagingFile::new(
                    format!("p{partition}f{row}"),
                    ds_id,
                    format!("/p{partition}/file{row}.txt"),
                    format!("file{row}.txt"),
                    EntryType::File,
                ),
            )
            .unwrap();
        }
    }

    let mut manifest = StagingManifest::create(ds_id, "/test.E01", "E01");
    manifest.partitions.push(done_partition(0, "P0", 3));
    manifest.partitions.push(done_partition(1, "P1", 2));
    let progress = std::sync::Mutex::new(Vec::new());
    let callback = |completed, total| progress.lock().unwrap().push((completed, total));

    let stats = merge_all_staging_to_main_with_catalog(
        &mut source.conn,
        tmp.path(),
        ds_id,
        &manifest,
        &source.storage,
        Some(&callback),
        None,
        None,
    )
    .unwrap();

    assert_eq!(stats.staging_rows, 5);
    assert_eq!(stats.merged_rows, 5);
    assert_eq!(stats.ignored_rows, 0);
    assert_eq!(*progress.lock().unwrap(), vec![(1, 2), (2, 2)]);
    let records = source.catalog_records();
    assert_eq!(records.len(), 7);
    let missing_partition_index = records
        .iter()
        .filter(|record| record.partition_index.is_none())
        .count();
    let unexpected_partition_index = records
        .iter()
        .filter(|record| !matches!(record.partition_index, Some(0 | 1)))
        .count();
    assert_eq!(missing_partition_index, 0);
    assert_eq!(unexpected_partition_index, 0);
    let unknown_encryption_rows = records
        .iter()
        .filter(|record| {
            matches!(
                record.entry_type,
                persistence_source::store::CatalogEntryType::File
            ) && record.encrypted.is_none()
        })
        .count();
    assert_eq!(unknown_encryption_rows, 5);
}

#[test]
fn staging_merge_projects_fjall_before_committing_sqlite_projection() {
    let tmp = tempfile::TempDir::new().unwrap();
    let ds_id = "ds-fjall-first";
    let mut source = NativeSourceFixture::new(tmp.path(), ds_id);
    let staging = open_partition_staging(tmp.path(), ds_id, 0).unwrap();
    test_fixtures::insert_file(
        &staging,
        &StagingFile::new("f1", ds_id, "/f1", "f1", EntryType::File),
    )
    .unwrap();
    drop(staging);
    let mut manifest = StagingManifest::create(ds_id, "/test.E01", "E01");
    manifest.partitions.push(done_partition(0, "P0", 1));

    merge_all_staging_to_main_with_catalog(
        &mut source.conn,
        tmp.path(),
        ds_id,
        &manifest,
        &source.storage,
        None,
        None,
        None,
    )
    .unwrap();

    let detail_tables = test_fixtures::source_detail_table_count(&source.conn).unwrap();
    assert_eq!(detail_tables, 0);
    let records = source.catalog_records();
    assert_eq!(records.len(), 2);
    assert!(records.iter().any(|record| record.id == "f1"));
}

#[test]
fn staging_merge_preserves_encrypted_file_flag() {
    let tmp = tempfile::TempDir::new().unwrap();
    let ds_id = "ds-encrypted";
    let mut source = NativeSourceFixture::new(tmp.path(), ds_id);
    let staging = open_partition_staging(tmp.path(), ds_id, 0).unwrap();
    let mut file = StagingFile::new(
        "efs-file",
        ds_id,
        "/secret.txt",
        "secret.txt",
        EntryType::File,
    );
    file.read_only = true;
    file.encrypted = Some(true);
    test_fixtures::insert_file(&staging, &file).unwrap();
    drop(staging);
    let mut manifest = StagingManifest::create(ds_id, "/test.E01", "E01");
    manifest.partitions.push(done_partition(0, "NTFS", 1));

    merge_all_staging_to_main_with_catalog(
        &mut source.conn,
        tmp.path(),
        ds_id,
        &manifest,
        &source.storage,
        None,
        None,
        None,
    )
    .unwrap();

    let record = source
        .catalog_records()
        .into_iter()
        .find(|record| record.id == "efs-file")
        .unwrap();
    assert!(record.read_only);
    assert_eq!(record.encrypted, Some(true));
}

#[test]
fn staging_merge_is_idempotent_after_merged_marker() {
    let tmp = tempfile::TempDir::new().unwrap();
    let ds_id = "ds-idempotent";
    let mut source = NativeSourceFixture::new(tmp.path(), ds_id);
    let staging = open_partition_staging(tmp.path(), ds_id, 0).unwrap();
    test_fixtures::insert_file(
        &staging,
        &StagingFile::new("f1", ds_id, "/f1", "f1", EntryType::File),
    )
    .unwrap();
    drop(staging);
    let mut manifest = StagingManifest::create(ds_id, "/test.E01", "E01");
    manifest.partitions.push(done_partition(0, "P0", 1));

    assert_eq!(
        merge_all_staging_to_main_with_catalog(
            &mut source.conn,
            tmp.path(),
            ds_id,
            &manifest,
            &source.storage,
            None,
            None,
            None,
        )
        .unwrap()
        .merged_rows,
        1
    );
    assert_eq!(
        merge_all_staging_to_main_with_catalog(
            &mut source.conn,
            tmp.path(),
            ds_id,
            &manifest,
            &source.storage,
            None,
            None,
            None,
        )
        .unwrap()
        .merged_rows,
        0
    );
    let staging = open_partition_staging(tmp.path(), ds_id, 0).unwrap();
    assert_eq!(
        get_staging_meta(&staging, "merged").unwrap().as_deref(),
        Some(manifest.build_id.as_str())
    );
}

#[test]
fn staging_merge_conflict_is_visible_and_rolls_back() {
    let tmp = tempfile::TempDir::new().unwrap();
    let ds_id = "ds-conflict";
    let mut source = NativeSourceFixture::new(tmp.path(), ds_id);
    persistence_source::repositories::FileRepo::new(&source.conn)
        .insert_batch(&[domain::FileEntry {
            id: domain::FileEntryId("existing".into()),
            parent_id: None,
            data_source_id: domain::DataSourceId(ds_id.into()),
            path: "/existing".into(),
            name: "existing".into(),
            entry_type: domain::EntryType::File,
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
    let staging = open_partition_staging(tmp.path(), ds_id, 0).unwrap();
    test_fixtures::insert_file(
        &staging,
        &StagingFile::new("existing", ds_id, "/changed", "changed", EntryType::File),
    )
    .unwrap();
    drop(staging);
    let mut manifest = StagingManifest::create(ds_id, "/test.E01", "E01");
    manifest.partitions.push(done_partition(0, "P0", 1));

    let error = merge_all_staging_to_main_with_catalog(
        &mut source.conn,
        tmp.path(),
        ds_id,
        &manifest,
        &source.storage,
        None,
        None,
        None,
    )
    .unwrap_err();
    assert!(matches!(error, StagingError::Persistence(_)));
    let record = source
        .catalog_records()
        .into_iter()
        .find(|record| record.id == "existing")
        .unwrap();
    assert_eq!(record.path, "/existing");
    let staging = open_partition_staging(tmp.path(), ds_id, 0).unwrap();
    assert_eq!(get_staging_meta(&staging, "merged").unwrap(), None);
}

#[test]
fn staging_merge_rejects_foreign_source_without_writes_or_attachments() {
    let tmp = tempfile::TempDir::new().unwrap();
    let ds_id = "ds-failure";
    let mut foreign_source = NativeSourceFixture::new(tmp.path(), "foreign-source");
    let staging = open_partition_staging(tmp.path(), ds_id, 0).unwrap();
    test_fixtures::insert_file(
        &staging,
        &StagingFile::new("f1", ds_id, "/f1", "f1", EntryType::File),
    )
    .unwrap();
    drop(staging);
    let mut manifest = StagingManifest::create(ds_id, "/test.E01", "E01");
    manifest.partitions.push(done_partition(0, "P0", 1));

    let error = merge_all_staging_to_main_with_catalog(
        &mut foreign_source.conn,
        tmp.path(),
        ds_id,
        &manifest,
        &foreign_source.storage,
        None,
        None,
        None,
    )
    .expect_err("a foreign source target must be rejected before reading staging");
    assert!(
        error
            .to_string()
            .contains("catalog staging source identity mismatch"),
        "unexpected merge target error: {error}"
    );
    assert!(foreign_source.catalog_records().is_empty());
    assert!(!attached_db_names(&foreign_source.conn)
        .iter()
        .any(|name| name == "staging"));
    let staging = open_partition_staging(tmp.path(), ds_id, 0).unwrap();
    assert_eq!(get_staging_meta(&staging, "merged").unwrap(), None);
}

#[test]
fn staging_merge_skips_previously_merged_and_empty_databases() {
    let tmp = tempfile::TempDir::new().unwrap();
    let ds_id = "ds-skip";
    let mut source = NativeSourceFixture::new(tmp.path(), ds_id);
    let staging = open_partition_staging(tmp.path(), ds_id, 0).unwrap();
    let mut manifest = StagingManifest::create(ds_id, "/test.E01", "E01");
    set_staging_meta(&staging, "merged", &manifest.build_id).unwrap();
    drop(staging);
    let _empty = open_partition_staging(tmp.path(), ds_id, 1).unwrap();
    drop(_empty);
    manifest.partitions.push(done_partition(0, "P0", 0));
    manifest.partitions.push(done_partition(1, "P1", 0));

    assert_eq!(
        merge_all_staging_to_main_with_catalog(
            &mut source.conn,
            tmp.path(),
            ds_id,
            &manifest,
            &source.storage,
            None,
            None,
            None,
        )
        .unwrap()
        .merged_rows,
        0
    );
}
