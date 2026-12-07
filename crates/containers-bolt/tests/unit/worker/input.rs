use super::*;

fn message() -> wire::ReadRequest {
    wire::ReadRequest {
        protocol_version: wire::ProtocolVersion::V1 as i32,
        request_id: "read-1".into(),
        input_path: "source.db".into(),
        input_size: 4096,
        input_sha256: vec![7; 32],
        options: Some(wire::ReadOptions {
            prefix: vec![b"v1".to_vec(), vec![0, 255, 1]],
            record_keys: vec![b"digest".to_vec()],
            value_keys: vec![],
            parent_depth: Some(2),
            bucket_parent_depth: Some(0),
            parent_suffix: vec![b"target".to_vec()],
            include_buckets: true,
            max_file_bytes: 1024 * 1024,
            max_entries: 4096,
            max_depth: 32,
            max_output_bytes: 1024 * 1024,
        }),
        limits: Some(wire::ResourceLimits {
            memory_limit_bytes: 64 * 1024 * 1024,
            max_runtime_millis: 1000,
        }),
    }
}

#[test]
fn binary_request_preserves_keys_hash_presence_and_limits() {
    let input = decode(&message().encode_to_vec()).unwrap();
    assert_eq!(input.input_sha256, [7; 32]);
    assert_eq!(input.options.prefix[1], [0, 255, 1]);
    assert_eq!(input.options.parent_depth, Some(2));
    assert_eq!(input.options.bucket_parent_depth, Some(0));
    assert_eq!(input.options.value_keys, Vec::<Vec<u8>>::new());
    assert_eq!(input.limits.memory_limit_bytes, 64 * 1024 * 1024);
    assert_eq!(input.options.max_output_bytes, 1024 * 1024);
}

#[test]
fn binary_request_requires_identity_options_and_resource_budget() {
    let mut input = message();
    input.input_sha256.pop();
    assert!(decode(&input.encode_to_vec()).is_err());
    input = message();
    input.options = None;
    assert!(decode(&input.encode_to_vec()).is_err());
    input = message();
    input.limits = None;
    assert!(decode(&input.encode_to_vec()).is_err());
    input = message();
    input.limits.as_mut().unwrap().max_runtime_millis = 0;
    assert!(decode(&input.encode_to_vec()).is_err());
    input = message();
    input.options.as_mut().unwrap().max_output_bytes = 64 * 1024 * 1024 + 1;
    assert!(decode(&input.encode_to_vec()).is_err());
    assert!(decode(&[255]).is_err());
}

#[test]
fn input_verification_rejects_same_size_replacement_and_size_changes() {
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/go-bbolt.db");
    let mut bytes = std::fs::read(fixture).unwrap();
    let workspace =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/bolt-worker-tests");
    std::fs::create_dir_all(&workspace).unwrap();
    let workspace = tempfile::tempdir_in(&workspace).unwrap();
    let path = workspace.path().join("input.db");
    std::fs::write(&path, &bytes).unwrap();
    let mut message = message();
    message.input_path = path.to_str().unwrap().into();
    message.input_size = bytes.len() as u64;
    message.input_sha256 = Sha256::digest(&bytes).to_vec();
    let mut input = decode(&message.encode_to_vec()).unwrap();
    drop(verify_file(&input).unwrap());
    bytes[0] ^= 1;
    std::fs::write(&path, &bytes).unwrap();
    assert!(matches!(verify_file(&input), Err(InputError::Changed)));
    input.input_size -= 1;
    assert!(matches!(verify_file(&input), Err(InputError::Changed)));
}

fn verified_request() -> (tempfile::TempDir, BoltWorkerInput) {
    let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.codex-tmp/bolt-verified-file");
    std::fs::create_dir_all(&workspace).unwrap();
    let directory = tempfile::tempdir_in(workspace).unwrap();
    let path = directory.path().join("input.db");
    let bytes = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/go-bbolt.db"),
    )
    .unwrap();
    std::fs::write(&path, &bytes).unwrap();
    let mut request = message();
    request.input_path = path.to_str().unwrap().into();
    request.input_size = bytes.len() as u64;
    request.input_sha256 = Sha256::digest(&bytes).to_vec();
    let mut input = decode(&request.encode_to_vec()).unwrap();
    input.options.prefix.clear();
    input.options.record_keys.clear();
    input.options.value_keys = vec![b"foo".to_vec()];
    input.options.parent_depth = None;
    input.options.bucket_parent_depth = None;
    input.options.parent_suffix.clear();
    (directory, input)
}

#[cfg(unix)]
#[test]
fn verified_input_survives_atomic_path_replacement_until_decoding_finishes() {
    let (directory, input) = verified_request();
    let file = verify_file(&input).unwrap();
    let replacement = directory.path().join("replacement.db");
    let mut bytes = std::fs::read(&input.input_path).unwrap();
    bytes[4096 + 72] ^= 1;
    std::fs::write(&replacement, &bytes).unwrap();
    std::fs::rename(&replacement, &input.input_path).unwrap();
    let report = crate::read_bolt_file(file, &input.options).unwrap();
    assert_eq!(report.metadata.txid, 3);
    assert_eq!(
        report
            .entries
            .iter()
            .find(|entry| entry.key == b"foo")
            .unwrap()
            .value
            .as_deref(),
        Some(b"new-value".as_slice()),
    );
    assert_eq!(
        crate::read_bolt(&input.input_path, &input.options)
            .unwrap()
            .metadata
            .txid,
        2,
    );
}

#[cfg(unix)]
#[test]
fn verified_input_holds_the_shared_lock_until_its_handle_is_released() {
    let (_directory, input) = verified_request();
    let file = verify_file(&input).unwrap();
    let writer = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&input.input_path)
        .unwrap();
    assert!(writer.try_lock().is_err());
    drop(file);
    writer.try_lock().unwrap();
}

#[cfg(windows)]
#[test]
fn verified_input_denies_writes_and_deletion_until_its_handle_is_released() {
    let (_directory, input) = verified_request();
    let file = verify_file(&input).unwrap();
    assert!(OpenOptions::new()
        .write(true)
        .open(&input.input_path)
        .is_err());
    assert!(std::fs::remove_file(&input.input_path).is_err());
    let report = crate::read_bolt_file(file, &input.options).unwrap();
    assert_eq!(report.metadata.txid, 3);
    std::fs::remove_file(&input.input_path).unwrap();
}
