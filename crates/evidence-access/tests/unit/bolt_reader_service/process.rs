use super::*;

#[test]
fn worker_resolution_requires_registered_host_or_explicit_worker_location() {
    let root = tempfile::tempdir().unwrap();
    let current = root.path().join("arbitrary-test.exe");
    let host = std::env::current_exe().unwrap();
    std::fs::copy(&host, &current).unwrap();
    assert!(matches!(
        resolve_executable(&current, None, None),
        Err(BoltReadError::MissingWorker)
    ));
    assert_eq!(
        resolve_executable(&current, None, Some(&host)).unwrap(),
        host
    );
    assert!(matches!(
        resolve_executable(&current, Some(root.path().join("missing")), Some(&host)),
        Err(BoltReadError::MissingWorker),
    ));
    assert!(matches!(
        resolve_executable(&current, Some("relative-worker".into()), None),
        Err(BoltReadError::InvalidInput),
    ));
    assert_eq!(
        resolve_executable(&current, Some(host.clone()), None).unwrap(),
        host
    );
}

#[test]
fn worker_deadline_terminates_real_database_read() {
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../containers-bolt/tests/fixtures/go-bbolt.db"
    ))
    .unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let path = workspace.path().join("input.db");
    std::fs::write(&path, &bytes).unwrap();
    let mut request = crate::bolt_reader_service::profile::request(
        crate::bolt_reader_service::BoltReadMode::EtcdMetadata,
        bytes.len() as u64,
    );
    request.input_path = path.to_str().unwrap().into();
    request.input_sha256 = infrastructure::hashing::sha256_bytes(&bytes);
    request.limits.max_runtime_millis = 1;
    let started = Instant::now();
    let result = execute(&request, &AtomicBool::new(false));
    assert!(matches!(
        result,
        Err(BoltReadError::Timeout | BoltReadError::WorkerFailed)
    ));
    assert!(started.elapsed() < Duration::from_secs(2));
    std::fs::remove_file(path).expect("terminated worker releases input handles");
}
