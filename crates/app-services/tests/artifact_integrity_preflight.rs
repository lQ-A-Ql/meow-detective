use app_services::cases as case_service;
use app_services::evidence::scan_case;
use app_services::evidence::scan_case_preflight;
use app_services::evidence::RecoveryDisposition;
use artifact_storage::ArtifactStore;
use persistence_sqlite::repositories::ArtifactObjectRecord;
use persistence_sqlite::repositories::StorageControlRepo;
use std::{
    io::{Read, Write},
    time::Instant,
};

#[test]
fn preflight_reads_metadata_and_access_and_full_scan_verify_content() {
    let parent = tempfile::tempdir().unwrap();
    let case = case_service::create_case(parent.path(), "Artifact integrity", None).unwrap();
    let store = ArtifactStore::new(&case.case_root).unwrap();
    let object = store
        .put_reader(std::io::repeat(13).take(32 * 1024 * 1024))
        .unwrap();
    let mut connection = case.write_session().unwrap();
    StorageControlRepo::new(&*connection)
        .register_artifact_object(&ArtifactObjectRecord {
            object_id: "integrity-object".into(),
            case_id: case.meta.id.0.clone(),
            sha256: object.address.as_str().into(),
            original_length: object.length as i64,
            stored_length: object.length as i64,
            media_type: "application/octet-stream".into(),
            compression: "none".into(),
            relative_path: object
                .path
                .strip_prefix(&case.case_root)
                .unwrap()
                .to_string_lossy()
                .into_owned(),
            write_state: "ready".into(),
        })
        .unwrap();
    let started = Instant::now();
    assert_eq!(
        scan_case_preflight(&mut connection, &case.case_root, &case.meta.id.0)
            .unwrap()
            .disposition,
        RecoveryDisposition::Ready
    );
    let metadata_elapsed = started.elapsed();
    let started = Instant::now();
    assert_eq!(
        scan_case(&mut connection, &case.case_root, &case.meta.id.0)
            .unwrap()
            .disposition,
        RecoveryDisposition::Ready
    );
    eprintln!(
        "artifact_bytes={} metadata_ms={} sha256_ms={}",
        object.length,
        metadata_elapsed.as_millis(),
        started.elapsed().as_millis()
    );
    let mut output = std::fs::OpenOptions::new()
        .write(true)
        .open(&object.path)
        .unwrap();
    output.write_all(&[14]).unwrap();
    output.sync_all().unwrap();
    drop(output);
    assert_eq!(
        scan_case_preflight(&mut connection, &case.case_root, &case.meta.id.0)
            .unwrap()
            .disposition,
        RecoveryDisposition::Ready
    );
    assert!(store.read(&object.address).is_err());
    assert_eq!(
        scan_case(&mut connection, &case.case_root, &case.meta.id.0)
            .unwrap()
            .disposition,
        RecoveryDisposition::RepairRequired
    );
    assert_eq!(
        case_service::open_case(&case.case_root).unwrap().meta.id,
        case.meta.id
    );
}
