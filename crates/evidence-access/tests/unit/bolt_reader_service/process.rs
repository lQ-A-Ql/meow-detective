use super::*;

fn workspace() -> tempfile::TempDir {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.codex-tmp/bolt-worker-process");
    std::fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

fn database_request() -> (tempfile::TempDir, BoltWorkerInput) {
    use sha2::{Digest, Sha256};
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../containers-bolt/tests/fixtures/go-bbolt.db"
    ))
    .unwrap();
    let workspace = workspace();
    let path = workspace.path().join("input.db");
    std::fs::write(&path, &bytes).unwrap();
    let mut input = crate::bolt_reader_service::profile::request(
        crate::bolt_reader_service::BoltReadMode::EtcdMetadata,
        bytes.len() as u64,
    );
    input.input_path = path;
    input.input_sha256 = Sha256::digest(&bytes).into();
    (workspace, input)
}

#[test]
fn worker_resolution_requires_registered_host_or_explicit_worker_location() {
    let root = workspace();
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
    let (_workspace, mut request) = database_request();
    request.limits.max_runtime_millis = 1;
    let started = Instant::now();
    let result = execute(&request, &AtomicBool::new(false));
    assert!(matches!(
        result,
        Err(BoltReadError::Timeout | BoltReadError::WorkerFailed)
    ));
    assert!(started.elapsed() < Duration::from_secs(2));
    std::fs::remove_file(&request.input_path).expect("terminated worker releases input handles");
}

#[test]
fn worker_rejects_same_size_input_replacement() {
    let (_workspace, request) = database_request();
    let mut bytes = std::fs::read(&request.input_path).unwrap();
    bytes[0] ^= 1;
    std::fs::write(&request.input_path, bytes).unwrap();
    assert!(matches!(
        execute(&request, &AtomicBool::new(false)),
        Err(BoltReadError::InputChanged),
    ));
    std::fs::remove_file(&request.input_path).expect("worker releases changed input");
}

#[test]
fn worker_preserves_output_limit_failure_category() {
    let (_workspace, mut request) = database_request();
    request.options.max_output_bytes = 64;
    assert!(matches!(
        execute(&request, &AtomicBool::new(false)),
        Err(BoltReadError::OutputLimit),
    ));
    std::fs::remove_file(&request.input_path).expect("bounded worker releases input");
}
