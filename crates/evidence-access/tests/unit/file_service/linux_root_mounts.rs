use super::*;
crate::native_source_test_support!();
use crate::datasource_service::{ImageFilesystemKind, PartitionRecord, PartitionStatus};
use domain::{EntryType, FileEntry, FileEntryId};
use std::ops::Deref;

const FS_UUID: &str = "10325476-98ba-dcfe-1122-334455667788";
const PART_UUID: &str = "00112233-4455-6677-8899-AABBCCDDEEFF";

#[test]
fn shared_root_matcher_distinguishes_filesystem_partition_and_native_lvm_identities() {
    assert!(matches_linux_root_spec(
        "/dev/pve/root",
        None,
        None,
        Some(("pve", "root"))
    ));
    assert!(matches_linux_root_spec(
        "/dev/mapper/vg--a-root--lv",
        None,
        None,
        Some(("vg-a", "root-lv"))
    ));
    assert!(matches_linux_root_spec(
        &format!("UUID={FS_UUID}"),
        Some(FS_UUID),
        None,
        None
    ));
    assert!(!matches_linux_root_spec(
        &format!("UUID={PART_UUID}"),
        Some(FS_UUID),
        Some(PART_UUID),
        None
    ));
    assert!(!matches_linux_root_spec(
        "/dev/pve/other",
        None,
        None,
        Some(("pve", "root"))
    ));
}
struct TestDb {
    _root: tempfile::TempDir,
    conn: Connection,
}

impl Deref for TestDb {
    type Target = Connection;

    fn deref(&self) -> &Self::Target {
        &self.conn
    }
}

fn setup() -> TestDb {
    let root = tempfile::TempDir::new().unwrap();
    let case_root = root.path().join("case");
    let source_id = DataSourceId("source".into());
    let conn = persistence_source::control::open_source_db(&case_root, &source_id).unwrap();
    let partition_storage =
        persistence_source::runtime::open_source_for_build(&conn, &source_id).unwrap();
    let partitions: Vec<_> = (1..=2)
        .map(|index| PartitionRecord {
            index,
            name: format!("Partition {index}"),
            kind_label: "Ext4".into(),
            type_guid: None,
            gpt_partition_uuid: Some(if index == 1 {
                PART_UUID.into()
            } else {
                "11223344-5566-7788-99AA-BBCCDDEEFF00".into()
            }),
            filesystem_uuid: Some(if index == 1 {
                FS_UUID.into()
            } else {
                "a0325476-98ba-dcfe-1122-334455667788".into()
            }),
            offset: 0,
            length: 8192,
            status: PartitionStatus::Supported,
            filesystem: Some(ImageFilesystemKind::Ext4),
            lvm_identity: None,
        })
        .collect();
    crate::partition_storage_service::replace_from_probe(
        &partition_storage,
        &DataSourceId("source".into()),
        &partitions,
        None,
    )
    .unwrap();
    test_support::mark_source_projection_complete(&conn, &source_id.0);
    TestDb { _root: root, conn }
}

fn insert_fstab(conn: &Connection, source: &str, index: u32, path: &str, text: &str) {
    persistence_source::repositories::catalog_file_repo::upsert_files_with_partition(
        conn,
        &[FileEntry {
            id: FileEntryId(format!("{source}-{index}")),
            parent_id: None,
            data_source_id: DataSourceId(source.into()),
            path: path.into(),
            name: "fstab".into(),
            entry_type: EntryType::File,
            size: Some(text.len() as u64),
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
        }],
        index as usize,
    )
    .unwrap();
    test_support::mark_source_projection_complete(conn, source);
}

fn resolve(conn: &Connection, text: &str) -> Vec<LinuxRootMount> {
    let records = crate::partition_query_service::PartitionQueryRepo::new(conn)
        .find_by_data_source("source")
        .unwrap();
    let (partitions, _) = super::super::partition_identity::summaries(&records);
    collect(
        conn,
        &DataSourceId("source".into()),
        &partitions,
        &records,
        |id, _| {
            assert_eq!(id.0, "source-1");
            Ok(text.as_bytes().to_vec())
        },
    )
    .unwrap()
}

#[test]
fn root_uuid_and_partuuid_resolve_to_distinct_observed_identities() {
    for spec in [
        format!("UUID={FS_UUID}"),
        format!("PARTUUID={}", PART_UUID.to_lowercase()),
    ] {
        let conn = setup();
        let text = format!(
            "# root config\n{spec}\t/ ext4 defaults 0 1\nUUID=missing /home ext4 defaults 0 2\n"
        );
        insert_fstab(&conn, "source", 1, "[P1]/etc/fstab", &text);
        let roots = resolve(&conn, &text);
        assert_eq!(roots.len(), 1);
        assert_eq!(roots[0].status, "confirmed");
        assert_eq!(roots[0].evidence_path, "[P1]/etc/fstab");
        assert_eq!(roots[0].evidence_line, 2);
        assert_eq!(roots[0].resolved_partition_index, Some(1));
        assert_eq!(roots[0].filesystem_uuid.as_deref(), Some(FS_UUID));
        assert_eq!(roots[0].gpt_partition_uuid.as_deref(), Some(PART_UUID));
    }
}

#[test]
fn duplicate_uuid_or_conflicting_root_lines_never_confirm_a_target() {
    for duplicate_uuid in [true, false] {
        let conn = setup();
        let text = if duplicate_uuid {
            format!("UUID={FS_UUID} / ext4 defaults 0 1\n")
        } else {
            format!("UUID={FS_UUID} / ext4 defaults 0 1\n/dev/sda2 / ext4 defaults 0 1\n")
        };
        insert_fstab(&conn, "source", 1, "etc/fstab", &text);
        let records = crate::partition_query_service::PartitionQueryRepo::new(&conn)
            .find_by_data_source("source")
            .unwrap();
        let (mut partitions, _) = super::super::partition_identity::summaries(&records);
        if duplicate_uuid {
            partitions[1].filesystem_uuid = Some(FS_UUID.into());
        }
        let roots = collect(
            &conn,
            &DataSourceId("source".into()),
            &partitions,
            &records,
            |_, _| Ok(text.as_bytes().to_vec()),
        )
        .unwrap();
        assert!(!roots.is_empty());
        assert!(roots.iter().all(|root| root.status == "ambiguous"
            && root.resolved_partition_index.is_none()
            && root.filesystem_uuid.is_none()));
    }
}

#[test]
fn fstab_is_source_scoped_case_sensitive_and_requires_complete_bytes() {
    let conn = setup();
    let text = format!("UUID={FS_UUID} / ext4 defaults 0 1\n");
    assert!(
        persistence_source::repositories::catalog_file_repo::upsert_files_with_partition(
            &conn,
            &[FileEntry {
                id: FileEntryId("foreign-fstab".into()),
                parent_id: None,
                data_source_id: DataSourceId("other".into()),
                path: "etc/fstab".into(),
                name: "fstab".into(),
                entry_type: EntryType::File,
                size: Some(text.len() as u64),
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
            }],
            1,
        )
        .is_err()
    );
    insert_fstab(&conn, "source", 2, "ETC/fstab", &text);
    assert!(resolve(&conn, &text).is_empty());
    insert_fstab(&conn, "source", 1, "etc/fstab", &text);
    assert!(resolve(&conn, "UUID=partial").is_empty());
}

#[test]
fn lvm_escaped_mapper_name_is_matched_against_stored_vg_and_lv_names() {
    let conn = setup();
    let database_path: String = conn
        .query_row("PRAGMA database_list", [], |row| row.get(2))
        .unwrap();
    let case_root = std::path::Path::new(&database_path)
        .parent()
        .and_then(std::path::Path::parent)
        .and_then(std::path::Path::parent)
        .expect("source database case root");
    let storage = persistence_source::runtime::open_source_read_write(case_root, "source").unwrap();
    let snapshot = storage.snapshot();
    let mut partitions = storage
        .partition_list_by_source(
            &snapshot,
            "source",
            None,
            persistence_source::fjall::ScanDirection::Forward,
            256,
        )
        .unwrap()
        .records;
    partitions
        .iter_mut()
        .find(|partition| partition.partition_index == 1)
        .expect("partition 1")
        .lvm_vg_name = Some("vg-main".to_owned());
    partitions
        .iter_mut()
        .find(|partition| partition.partition_index == 1)
        .expect("partition 1")
        .lvm_lv_name = Some("lv-root".to_owned());
    storage
        .partition_replace_by_source(
            "source",
            &partitions,
            persistence_source::fjall::PersistMode::Buffer,
        )
        .unwrap();
    storage.partition_projection_publish("source").unwrap();
    let text = "/dev/mapper/vg--main-lv--root / ext4 defaults 0 1\n";
    insert_fstab(&conn, "source", 1, "etc/fstab", text);
    assert_eq!(
        resolve(&conn, text)[0].filesystem_uuid.as_deref(),
        Some(FS_UUID)
    );
}

#[test]
fn unsupported_device_names_and_type_mismatches_remain_unresolved() {
    for spec in ["/dev/sda1", "LABEL=root", "UUID=missing"] {
        let conn = setup();
        let text = format!("{spec} / ext4 defaults 0 1\n");
        insert_fstab(&conn, "source", 1, "etc/fstab", &text);
        assert_eq!(resolve(&conn, &text)[0].status, "unresolved");
    }
    assert!(root_entries(
        "# UUID=x / ext4 defaults 0 1\nUUID=x /home ext4 defaults 0 2\nUUID=x / ext4"
    )
    .is_empty());
    let conn = setup();
    let text = format!("UUID={FS_UUID} / xfs defaults 0 1\n");
    insert_fstab(&conn, "source", 1, "etc/fstab", &text);
    assert_eq!(resolve(&conn, &text)[0].status, "unresolved");
}
