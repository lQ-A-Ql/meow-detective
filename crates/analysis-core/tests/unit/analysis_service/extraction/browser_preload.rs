use super::*;
use crate::analysis_service::extraction::reader::CandidateSource;
use domain::{DataSourceId, EntryType, FileEntry, FileEntryId};
use persistence_source::{SourceReadAccess, SourceWriteSession};

fn native_source() -> (tempfile::TempDir, SourceWriteSession) {
    let root = tempfile::tempdir().expect("create native source root");
    let source_dir = root.path().join("case/sources/source-1");
    std::fs::create_dir_all(&source_dir).expect("create source directory");
    let database_path = source_dir.join("source.db");
    let connection =
        SourceWriteSession::open_at_path(&database_path, "source-1").expect("open source database");
    let source = domain::DataSource {
        id: DataSourceId("source-1".into()),
        name: "source".into(),
        kind: domain::DataSourceKind::E01,
        source_path: "".into(),
        imported_at: chrono::Utc::now(),
        provenance: domain::DataSourceProvenance::unknown(),
    };
    persistence_source::repositories::DataSourceRepo::new(&connection)
        .upsert_source_local_metadata(&domain::CaseId("case-1".into()), &source)
        .expect("register source");
    (root, connection)
}

fn file_entry(id: &str, path: &str) -> FileEntry {
    FileEntry {
        id: FileEntryId(id.into()),
        parent_id: None,
        data_source_id: DataSourceId("source-1".into()),
        path: path.into(),
        name: path.rsplit('/').next().unwrap_or(path).into(),
        entry_type: EntryType::File,
        size: Some(0),
        ext: path.rsplit_once('.').map(|(_, ext)| ext.into()),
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
    }
}

fn candidate(path: &str) -> EvidenceCandidate {
    EvidenceCandidate {
        file_id: FileEntryId(format!("file:{path}")),
        data_source_id: "source-1".to_string(),
        partition_index: Some(2),
        path: path.to_string(),
        size: 4096,
        catalog_confirms_empty: false,
        encrypted: false,
        content_identity: format!("identity:{path}"),
        companions: Vec::new(),
        modified_at: None,
        evidence_kind: "browser".to_string(),
        parser: "browser.history".to_string(),
        category: "BrowserHistory".to_string(),
    }
}

#[test]
fn dpapi_preload_is_limited_to_chromium_secret_stores() {
    let history = candidate("Users/alice/AppData/Local/Google/Chrome/User Data/Default/History");
    let cookies =
        candidate("Users/alice/AppData/Local/Google/Chrome/User Data/Default/Network/Cookies");

    assert!(browser_roots(&[history]).is_empty());
    assert_eq!(browser_roots(&[cookies]).len(), 1);
}

#[test]
fn encrypted_chromium_secret_store_does_not_trigger_preload_reads() {
    let mut cookies =
        candidate("Users/alice/AppData/Local/Google/Chrome/User Data/Default/Network/Cookies");
    cookies.encrypted = true;

    assert!(browser_roots(&[cookies]).is_empty());
}

#[test]
fn identical_profile_paths_in_different_partitions_have_distinct_contexts() {
    let first =
        candidate("[P2]/Users/alice/AppData/Local/Google/Chrome/User Data/Default/Login Data");
    let mut second = first.clone();
    second.partition_index = Some(3);
    second.path = second.path.replace("[P2]", "[P3]");
    assert_eq!(browser_roots(&[first, second]).len(), 2);
}

fn input_workspace() -> tempfile::TempDir {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.codex-tmp/browser-preload-tests");
    std::fs::create_dir_all(&directory).unwrap();
    tempfile::tempdir_in(directory).unwrap()
}

#[test]
fn dependency_short_read_is_retryable() {
    let directory = input_workspace();
    let path = directory.path().join("dependency");
    std::fs::write(&path, b"complete").unwrap();
    let mut input = candidate("Windows/System32/config/SYSTEM");
    input.size = 8;
    std::fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(3)
        .unwrap();
    let result = read_locator(&input, &AtomicBool::new(false), &mut |_, _| {
        std::fs::File::open(&path)
            .map(|reader| CandidateSource::Reader(Box::new(reader)))
            .map_err(Into::into)
    });
    assert!(matches!(result, Err(AnalysisServiceError::Read(_))));
}

#[cfg(windows)]
#[test]
fn temporarily_unreadable_key_input_blocks_only_secret_stores() {
    use std::os::windows::fs::OpenOptionsExt;
    let directory = input_workspace();
    let (_source_root, conn) = native_source();
    let paths = [
        "Windows/System32/config/SYSTEM",
        "Windows/System32/config/SAM",
    ];
    let bytes = std::fs::read(testing::fixtures::tiny_registry_system_hive()).unwrap();
    let mut files = Vec::new();
    for path in paths {
        let physical = directory.path().join(path);
        std::fs::create_dir_all(physical.parent().unwrap()).unwrap();
        std::fs::write(&physical, &bytes).unwrap();
        let mut entry = file_entry(path, path);
        entry.size = Some(bytes.len() as u64);
        files.push(entry);
    }
    persistence_source::repositories::upsert_files_with_partition(&conn, &files, 2).unwrap();
    let catalog = preparation_catalog(&conn);
    let locked = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(directory.path().join(paths[0]))
        .unwrap();
    let secret = candidate("Users/alice/AppData/Local/Google/Chrome/User Data/Default/Login Data");
    let context = prepare_browser_preload(
        &catalog,
        &crate::analysis_service::extraction::registry_preload::RegistryPreloadContext::default(),
        std::slice::from_ref(&secret),
        &AtomicBool::new(false),
        None,
        &mut |input, _| {
            std::fs::File::open(directory.path().join(&input.path))
                .map(|reader| CandidateSource::Reader(Box::new(reader)))
                .map_err(Into::into)
        },
    )
    .unwrap();
    assert!(context.dependency_read_failure(&secret).is_some());
    let history = candidate("Users/alice/AppData/Local/Google/Chrome/User Data/Default/History");
    assert!(context.dependency_read_failure(&history).is_none());
    drop(locked);
}

#[test]
fn prepare_browser_preload_propagates_resource_busy() {
    use source_kernel::resources::ResourceError;
    let (_source_root, conn) = native_source();
    let paths = [
        "Windows/System32/config/SYSTEM",
        "Windows/System32/config/SAM",
    ];
    let files = paths
        .iter()
        .map(|path| {
            let mut entry = file_entry(path, path);
            entry.size = Some(16);
            entry
        })
        .collect::<Vec<_>>();
    persistence_source::repositories::upsert_files_with_partition(&conn, &files, 2).unwrap();
    let catalog = preparation_catalog(&conn);
    let secret = candidate("Users/alice/AppData/Local/Google/Chrome/User Data/Default/Login Data");
    let error = prepare_browser_preload(
        &catalog,
        &crate::analysis_service::extraction::registry_preload::RegistryPreloadContext::default(),
        std::slice::from_ref(&secret),
        &AtomicBool::new(false),
        None,
        &mut |_, _| {
            Err(evidence_access::file_service::FileServiceError::Io(
                ResourceError::Busy.into_io(),
            ))
        },
    )
    .err()
    .expect("ResourceError::Busy must propagate out of prepare_browser_preload");
    assert!(matches!(
        ResourceError::find(&error),
        Some(ResourceError::Busy)
    ));
}

#[test]
#[ignore = "requires FORENSICS_LIUYANG_E01_FIXTURE Liu Yang real sample"]
fn liuyang_preload_builds_app_bound_decryptor_via_service_path() {
    use artifacts_browser::{
        parse_chrome_cookies_with_decryptor, parse_chrome_passwords_with_decryptor,
        BrowserDecryptionStatus, BrowserSecretDecryptor,
    };
    use evidence_core::FileSystemReader as _;

    let fixture = std::env::var_os("FORENSICS_LIUYANG_E01_FIXTURE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| panic!("set FORENSICS_LIUYANG_E01_FIXTURE to run this test"));
    let mut image = image_e01::E01Reader::open(&fixture).expect("open E01");
    let probe = evidence_access::datasource_service::detect_image_filesystem(&mut image)
        .expect("probe E01");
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
    let boxed: Box<dyn evidence_core::EvidenceReader> =
        Box::new(image_e01::E01Reader::open(&fixture).expect("reopen E01"));
    let fs = fs_ntfs::NtfsReader::open(boxed, ntfs.offset).expect("open NTFS");

    let read_ntfs = |path: &str| -> Vec<u8> {
        let mut file = fs
            .open_file(path)
            .unwrap_or_else(|e| panic!("open {path}: {e}"));
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut file, &mut bytes).expect("read file");
        bytes
    };

    let (_source_root, conn) = native_source();
    let ntfs_paths = [
        "Windows/System32/config/SYSTEM",
        "Windows/System32/config/SAM",
        "Windows/System32/config/SECURITY",
        "Users/刘洋/AppData/Roaming/Microsoft/Protect/S-1-5-21-3769272433-4215870398-1251094-1002/be5aeb96-a7e8-4c30-9bf6-3da141dd6608",
        "Windows/System32/Microsoft/Protect/S-1-5-18/User/702810de-7de4-4baf-8748-cfdb8031ee08",
        "Users/刘洋/AppData/Local/Google/Chrome/User Data/Local State",
        "Users/刘洋/AppData/Local/Google/Chrome/User Data/Default/Network/Cookies",
        "Users/刘洋/AppData/Local/Google/Chrome/User Data/Default/Login Data",
        "ProgramData/Microsoft/Crypto/SystemKeys/7096db7aeb75c0d3497ecd56d355a695_32a3bf44-0767-4a67-8288-138d1cc50a88",
        "Program Files/Google/Chrome/Application/147.0.7727.102/elevation_service.exe",
    ];
    let files = ntfs_paths
        .iter()
        .enumerate()
        .map(|(index, path)| {
            let mut entry = file_entry(&format!("file:{index}"), &format!("[P2]/{path}"));
            entry.size = Some(read_ntfs(path).len() as u64);
            entry
        })
        .collect::<Vec<_>>();
    persistence_source::repositories::FileRepo::new(&conn)
        .insert_batch(&files)
        .expect("insert native file entries");

    let candidates = [
        "[P2]/Users/刘洋/AppData/Local/Google/Chrome/User Data/Default/Network/Cookies",
        "[P2]/Users/刘洋/AppData/Local/Google/Chrome/User Data/Default/Login Data",
    ]
    .into_iter()
    .map(candidate)
    .collect::<Vec<_>>();

    let mut reader = |candidate: &EvidenceCandidate, _limit: usize| {
        let path = candidate
            .path
            .strip_prefix("[P2]/")
            .unwrap_or(&candidate.path);
        Ok(CandidateSource::Bytes(read_ntfs(path)))
    };
    let cancel_token = AtomicBool::new(false);
    let catalog = preparation_catalog(&conn);
    let context = prepare_browser_preload(
        &catalog,
        &super::super::registry_preload::RegistryPreloadContext::default(),
        &candidates,
        &cancel_token,
        None,
        &mut reader,
    )
    .expect("browser preload");
    eprintln!("preload warnings: {:?}", context.warnings);

    let decryptor = context
        .decryptor_for(&candidates[0])
        .expect("decryptor for the Chrome profile root");
    assert!(
        decryptor.app_bound_error().is_none(),
        "App-Bound key must unwrap via the service path; error: {:?}",
        decryptor.app_bound_error()
    );

    fn strip(path: &str) -> &str {
        path.strip_prefix("[P2]/").unwrap_or(path)
    }
    let decryptor_ref: &dyn BrowserSecretDecryptor = decryptor;
    let cookies = parse_chrome_cookies_with_decryptor(
        &read_ntfs(strip(&candidates[0].path)),
        "Chrome",
        Some("Default"),
        Some(decryptor_ref),
    )
    .expect("parse cookies");
    let decrypted_cookies = cookies
        .iter()
        .filter(|cookie| cookie.decryption_status == BrowserDecryptionStatus::Decrypted)
        .count();
    eprintln!(
        "cookies: total={} decrypted={decrypted_cookies}",
        cookies.len()
    );
    assert!(decrypted_cookies > 0, "v20 cookies must decrypt");

    let passwords = parse_chrome_passwords_with_decryptor(
        &read_ntfs(strip(&candidates[1].path)),
        "Chrome",
        Some("Default"),
        Some(decryptor_ref),
    )
    .expect("parse passwords");
    let record = passwords
        .iter()
        .find(|password| password.url.contains("jlzb.vip"))
        .expect("documented jlzb.vip login record");
    assert_eq!(record.decryption_status, BrowserDecryptionStatus::Decrypted);
    assert_eq!(record.password_preview.as_deref(), Some("admin123"));
}

#[test]
fn locate_by_suffix_tolerates_all_stored_path_forms() {
    let (_source_root, conn) = native_source();
    let files = [
        "Windows/System32/config/SYSTEM",
        "[P3]/Windows/System32/config/SAM",
        "/Windows/System32/config/SECURITY",
        "ConfigWindows/System32/config/SOFTWARE",
    ]
    .iter()
    .enumerate()
    .map(|(index, path)| file_entry(&format!("file:{index}"), path))
    .collect::<Vec<_>>();
    persistence_source::repositories::FileRepo::new(&conn)
        .insert_batch(&files)
        .expect("insert native file entries");

    let catalog = preparation_catalog(&conn);
    assert!(
        catalog
            .suffix("source-1", "/windows/system32/config/system")
            .is_some(),
        "bare relative path without partition prefix must be found"
    );
    assert!(
        catalog
            .suffix("source-1", "/windows/system32/config/sam")
            .is_some(),
        "partition-prefixed path must still be found"
    );
    assert!(
        catalog
            .suffix("source-1", "/windows/system32/config/security")
            .is_some(),
        "leading-slash path must be found"
    );
    assert!(
        catalog
            .suffix("source-1", "/windows/system32/config/software")
            .is_none(),
        "segment-boundary mismatches must stay rejected"
    );
}

#[test]
fn elevation_service_selection_is_bound_to_the_chromium_family() {
    let (_source_root, conn) = native_source();
    let files = [
        (
            "edge",
            "Program Files/Microsoft/Edge/Application/120/elevation_service.exe",
        ),
        (
            "chrome",
            "Program Files/Google/Chrome/Application/147/elevation_service.exe",
        ),
    ]
    .into_iter()
    .map(|(id, path)| {
        let mut entry = file_entry(id, path);
        entry.size = Some(id.len() as u64);
        entry
    })
    .collect::<Vec<_>>();
    persistence_source::repositories::FileRepo::new(&conn)
        .insert_batch(&files)
        .expect("insert native file entries");
    let cancel = AtomicBool::new(false);
    let catalog = preparation_catalog(&conn);
    let mut reader = |candidate: &EvidenceCandidate, _limit: usize| {
        Ok(CandidateSource::Bytes(
            candidate.file_id.0.as_bytes().to_vec(),
        ))
    };

    let chrome = read_elevation_service(
        &catalog,
        "source-1",
        ChromiumFamily::Chrome,
        &cancel,
        &mut reader,
    )
    .expect("Chrome elevation service");
    let edge = read_elevation_service(
        &catalog,
        "source-1",
        ChromiumFamily::Edge,
        &cancel,
        &mut reader,
    )
    .expect("Edge elevation service");

    assert_eq!(chrome.as_deref(), Some(b"chrome".as_slice()));
    assert_eq!(edge.as_deref(), Some(b"edge".as_slice()));
}

fn preparation_catalog(conn: &(impl SourceReadAccess + ?Sized)) -> PreparationCatalog {
    crate::analysis_service::candidates::evidence_candidates_for_categories_with_preparation_and_probe(
        conn,
        &["Registry", "BrowserHistory"],
        &AtomicBool::new(false),
        &mut |_| Ok(None),
        |_| {},
    )
    .unwrap()
    .2
}
