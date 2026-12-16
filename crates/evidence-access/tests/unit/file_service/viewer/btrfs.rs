use super::*;
use std::{fs::File, path::Path};

#[test]
fn btrfs_catalog_partition_prefix_reads_the_public_native_file() {
    let workspace =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/btrfs-catalog-preview");
    std::fs::create_dir_all(&workspace).unwrap();
    let directory = tempfile::tempdir_in(workspace).unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/btrfs-pool");
    let image_path = directory.path().join("member.raw");
    std::io::copy(
        &mut flate2::read::GzDecoder::new(File::open(fixtures.join("dup/member.raw.gz")).unwrap()),
        &mut File::create(&image_path).unwrap(),
    )
    .unwrap();
    let expected = std::fs::read(fixtures.join("oracle.bin")).unwrap();
    let filesystem = fs_btrfs::BtrfsReader::open(
        Box::new(evidence_core::RawImageReader::open(&image_path).unwrap()),
        0,
    )
    .unwrap();
    assert_eq!(
        evidence_core::FileSystemReader::open_file_seekable(&filesystem, "[P0]/evidence.bin")
            .err()
            .unwrap()
            .kind(),
        std::io::ErrorKind::NotFound,
    );
    drop(filesystem);
    let connection = catalog(directory.path(), &image_path, expected.len() as u64);
    let descriptor = preview_descriptor_for_case(
        &connection,
        "btrfs-preview-case",
        &FileEntryId("btrfs-evidence".into()),
    )
    .unwrap();
    assert_eq!(descriptor.path, "[P0]/evidence.bin");
    assert_eq!(
        descriptor.partition_candidates[0].filesystem_kind,
        ImageFilesystemKind::Btrfs,
    );
    let mut context = &connection;
    let RangeContentReader::Seekable(mut reader) =
        open_range_content_for_descriptor_with_context(&mut context, &descriptor).unwrap()
    else {
        panic!("Btrfs file must provide native seek");
    };
    let mut actual = Vec::new();
    reader.read_to_end(&mut actual).unwrap();
    assert_eq!(actual, expected);
    reader.seek(SeekFrom::Start(65530)).unwrap();
    let mut boundary = [0; 32];
    reader.read_exact(&mut boundary).unwrap();
    assert_eq!(boundary, expected[65530..65562]);
    reader.seek(SeekFrom::End(0)).unwrap();
    assert_eq!(reader.read(&mut boundary).unwrap(), 0);
}

fn catalog(root: &Path, image_path: &Path, size: u64) -> SourceWriteSession {
    let source_id = DataSourceId("btrfs-preview-source".into());
    let connection = persistence_source::control::open_source_db(root, &source_id).unwrap();
    DataSourceRepo::new(&connection)
        .upsert_source_local_metadata(
            &CaseId("btrfs-preview-case".into()),
            &DataSource {
                id: source_id.clone(),
                name: "Btrfs public evidence".into(),
                kind: DataSourceKind::Raw,
                source_path: image_path.into(),
                imported_at: chrono::Utc::now(),
                provenance: DataSourceProvenance::unknown(),
            },
        )
        .unwrap();
    let file_id = FileEntryId("btrfs-evidence".into());
    FileRepo::new(&connection)
        .insert_batch(&[FileEntry {
            id: file_id.clone(),
            parent_id: None,
            data_source_id: source_id.clone(),
            path: "[P0]/evidence.bin".into(),
            name: "evidence.bin".into(),
            entry_type: EntryType::File,
            size: Some(size),
            ext: Some("bin".into()),
            deleted: false,
            hidden: false,
            system: false,
            encrypted: false,
            read_only: true,
            archive: false,
            unix_mode: None,
            created_at: None,
            modified_at: None,
            accessed_at: None,
            changed_at: None,
            hash_sha256: None,
        }])
        .unwrap();
    let store = persistence_source::runtime::open_store_for_write(&connection)
        .unwrap()
        .unwrap();
    let records =
        persistence_source::store::CatalogRecordStore::from_source_store((*store).clone());
    let mut file = records
        .get(&records.read_snapshot(), &source_id.0, &file_id.0)
        .unwrap()
        .unwrap();
    file.partition_index = Some(0);
    records
        .upsert(&file, persistence_source::store::PersistMode::SyncAll)
        .unwrap();
    persistence_source::store::PartitionRecordStore::from_source_store((*store).clone())
        .replace_by_source(
            &source_id.0,
            &[persistence_source::store::PartitionRecord {
                id: "btrfs-partition-0".into(),
                data_source_id: source_id.0.clone(),
                partition_index: 0,
                name: "Btrfs".into(),
                kind_label: "Btrfs".into(),
                status: "ready".into(),
                type_guid: None,
                offset: 0,
                length: std::fs::metadata(image_path).unwrap().len(),
                filesystem: Some("Btrfs".into()),
                unlock_hint: None,
                lvm_vg_uuid: None,
                lvm_vg_name: None,
                lvm_lv_uuid: None,
                lvm_lv_name: None,
                lvm_pv_offsets_json: None,
                lvm_pv_sources_json: None,
                gpt_disk_guid: None,
                gpt_partition_uuid: None,
                filesystem_uuid: None,
            }],
            persistence_source::store::PersistMode::SyncAll,
        )
        .unwrap();
    let (keyspace, key, marker) =
        persistence_source::runtime::partition_marker::partition_projection_marker(&source_id.0)
            .unwrap();
    store
        .write_envelope(
            keyspace,
            key,
            &marker,
            persistence_source::store::PersistMode::SyncAll,
        )
        .unwrap();
    drop(store);
    test_support::mark_source_projection_complete(&connection, &source_id.0);
    connection
}
