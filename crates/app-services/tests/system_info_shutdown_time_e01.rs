//! Verify extract_system_info_for_case surfaces the registry ShutdownTime as
//! the data source's last shutdown time on the liuyang sample.

use analysis_core::analysis_service::extract_system_info_for_case;
use domain::FileEntryId;
use evidence_access::datasource_service::detect_image_filesystem;
use evidence_core::{EvidenceReader, FileSystemReader};
use image_e01::E01Reader;
use std::io::Read;
use std::path::PathBuf;

#[test]
#[ignore = "requires FORENSICS_LIUYANG_E01_FIXTURE Liu Yang real sample"]
fn liuyang_system_info_reports_final_shutdown_time() {
    let fixture = std::env::var_os("FORENSICS_LIUYANG_E01_FIXTURE")
        .map(PathBuf::from)
        .expect("set FORENSICS_LIUYANG_E01_FIXTURE");
    let mut image = E01Reader::open(&fixture).expect("open E01");
    let probe = detect_image_filesystem(&mut image).expect("probe E01");
    let ntfs = probe
        .candidates
        .iter()
        .find(|candidate| {
            matches!(
                candidate.kind,
                evidence_access::datasource_service::ImageFilesystemKind::Ntfs
            )
        })
        .expect("NTFS candidate");
    let boxed: Box<dyn EvidenceReader> = Box::new(E01Reader::open(&fixture).expect("reopen E01"));
    let fs = fs_ntfs::NtfsReader::open(boxed, ntfs.offset).expect("open NTFS");
    let mut file = fs
        .open_file("Windows/System32/config/SYSTEM")
        .expect("open SYSTEM hive");
    let mut hive = Vec::new();
    file.read_to_end(&mut hive).expect("read SYSTEM hive");

    let root = tempfile::tempdir().unwrap();
    let conn = persistence_source::SourceWriteSession::open_or_create(
        root.path(),
        &domain::DataSourceId("ds-1".into()),
    )
    .unwrap();
    persistence_source::repositories::file_repo::FileRepo::new(&conn)
        .insert_batch(&[domain::FileEntry {
            id: FileEntryId("file:system".into()),
            parent_id: None,
            data_source_id: domain::DataSourceId("ds-1".into()),
            path: "[P3]/Windows/System32/config/SYSTEM".into(),
            name: "SYSTEM".into(),
            entry_type: domain::EntryType::File,
            size: Some(0),
            ext: Some(String::new()),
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

    let mut reader =
        move |_id: &FileEntryId, _limit: usize| -> Result<Vec<u8>, String> { Ok(hive.clone()) };
    let info = extract_system_info_for_case(&conn, &mut reader);
    eprintln!("system info warnings: {:?}", info.warnings);
    assert_eq!(
        info.shutdown_time.as_deref(),
        Some("2026-04-20T16:25:35.045057200+00:00"),
        "system info must surface the registry ShutdownTime as the last shutdown"
    );
}
