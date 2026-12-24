use evidence_access::bolt_reader_service::{
    decode_staged_file, BoltReadError, BoltReadMode, StagedBoltFile,
};
use sha2::{Digest, Sha256};
use source_kernel::resources::{global_pool, Resources, MIB};
use source_reconstruction::cluster_service::{
    parse_etcd_bolt_metadata_from_staged_file, read_and_parse, KubernetesArtifactKind,
    KubernetesMemberArtifact, KubernetesParsedArtifact,
};
use std::io::Cursor;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc, Mutex,
};
use std::time::Duration;

static POOL_GATE: Mutex<()> = Mutex::new(());

fn fixture() -> Vec<u8> {
    std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../containers-bolt/tests/fixtures/go-bbolt.db"
    ))
    .unwrap()
}

fn workspace() -> tempfile::TempDir {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.codex-tmp/bolt-reader-pipeline");
    std::fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

#[test]
fn shared_worker_routes_containerd_and_etcd_with_evidence_values_redacted() {
    let _gate = POOL_GATE.lock().unwrap_or_else(|p| p.into_inner());
    let workspace = workspace();
    let cancel = AtomicBool::new(false);
    let bytes = fixture();
    let mut cursor = Cursor::new(&bytes);
    let staged = StagedBoltFile::stage_from_reader(
        workspace.path(),
        &mut cursor,
        bytes.len() as u64,
        BoltReadMode::ContainerdImages.max_file_bytes(),
        &cancel,
    )
    .unwrap();
    let images = decode_staged_file(&staged, BoltReadMode::ContainerdImages, &cancel).unwrap();
    assert_eq!(images.report().entries.len(), 4);
    assert_eq!(
        images
            .report()
            .entries
            .iter()
            .filter(|entry| entry.value.is_some())
            .count(),
        2
    );
    drop(images);
    drop(staged);
    let mut cursor = Cursor::new(&bytes);
    let staged = StagedBoltFile::stage_from_reader(
        workspace.path(),
        &mut cursor,
        bytes.len() as u64,
        512 * MIB,
        &cancel,
    )
    .unwrap();
    let summary = parse_etcd_bolt_metadata_from_staged_file(&staged, &cancel).unwrap();
    drop(staged);
    assert_eq!(summary.txid, 3);
    assert_eq!(summary.key_count, 2058);
    assert!(summary
        .entries
        .iter()
        .filter(|entry| entry.value_length.is_some_and(|length| length > 0))
        .all(|entry| entry.value_redacted));
    assert_eq!(std::fs::read_dir(workspace.path()).unwrap().count(), 0);
}

#[test]
fn corrupted_metadata_and_cancelled_request_release_workspace_files() {
    let _gate = POOL_GATE.lock().unwrap_or_else(|p| p.into_inner());
    let workspace = workspace();
    let mut bytes = fixture();
    bytes[72] ^= 1;
    bytes[4096 + 72] ^= 1;
    let mut bad_cursor = Cursor::new(&bytes);
    let bad_staged = StagedBoltFile::stage_from_reader(
        workspace.path(),
        &mut bad_cursor,
        bytes.len() as u64,
        BoltReadMode::ContainerdImages.max_file_bytes(),
        &AtomicBool::new(false),
    )
    .unwrap();
    assert!(matches!(
        decode_staged_file(
            &bad_staged,
            BoltReadMode::ContainerdImages,
            &AtomicBool::new(false)
        ),
        Err(BoltReadError::Decode)
    ));
    drop(bad_staged);
    let good = fixture();
    let mut good_cursor = Cursor::new(&good);
    let good_staged = StagedBoltFile::stage_from_reader(
        workspace.path(),
        &mut good_cursor,
        good.len() as u64,
        BoltReadMode::EtcdMetadata.max_file_bytes(),
        &AtomicBool::new(false),
    )
    .unwrap();
    assert!(matches!(
        decode_staged_file(
            &good_staged,
            BoltReadMode::EtcdMetadata,
            &AtomicBool::new(true)
        ),
        Err(BoltReadError::Cancelled)
    ));
    drop(good_staged);
    assert_eq!(std::fs::read_dir(workspace.path()).unwrap().count(), 0);
}

#[test]
fn staged_file_decode_matches_buffer_decode_and_rejects_post_stage_tampering() {
    let _gate = POOL_GATE.lock().unwrap_or_else(|p| p.into_inner());
    let workspace = workspace();
    let cancel = AtomicBool::new(false);
    let bytes = fixture();
    let expected_hex = hex::encode(Sha256::digest(&bytes));
    let mut cursor = Cursor::new(&bytes);
    let staged = StagedBoltFile::stage_from_reader(
        workspace.path(),
        &mut cursor,
        bytes.len() as u64,
        512 * MIB,
        &cancel,
    )
    .unwrap();
    assert_eq!(staged.input_size(), bytes.len() as u64);
    assert_eq!(staged.input_sha256_hex(), expected_hex);

    let from_file = decode_staged_file(&staged, BoltReadMode::EtcdMetadata, &cancel).unwrap();
    let summary = parse_etcd_bolt_metadata_from_staged_file(&staged, &cancel).unwrap();
    assert_eq!(from_file.report().entries.len(), summary.entries.len());
    assert_eq!(summary.txid, 3);
    assert_eq!(summary.key_count, 2058);

    // Tamper the staged file on disk to confirm worker independent verification rejects it.
    let staged_entry = std::fs::read_dir(workspace.path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .next()
        .expect("staged file present");
    let mut tampered = bytes;
    tampered[0] ^= 0xff;
    std::fs::write(&staged_entry, &tampered).unwrap();
    assert!(matches!(
        decode_staged_file(&staged, BoltReadMode::EtcdMetadata, &cancel),
        Err(BoltReadError::InputChanged)
    ));
    drop(staged);
    assert_eq!(std::fs::read_dir(workspace.path()).unwrap().count(), 0);
}

#[test]
fn etcd_decode_queues_under_standard_quota_and_cancels_while_waiting() {
    let _gate = POOL_GATE.lock().unwrap_or_else(|p| p.into_inner());
    let workspace = workspace();
    let bytes = fixture();
    let cancel = Arc::new(AtomicBool::new(false));
    let mut cursor = Cursor::new(&bytes);
    let staged = Arc::new(
        StagedBoltFile::stage_from_reader(
            workspace.path(),
            &mut cursor,
            bytes.len() as u64,
            512 * MIB,
            &cancel,
        )
        .unwrap(),
    );

    // Constrain remaining global_pool() capacity to Standard (1536 MiB) even on Workstation hosts.
    let standard_cap = global_pool().available().bytes.saturating_sub(1536 * MIB);
    let _standard_window = global_pool()
        .acquire_blocking(
            Resources {
                bytes: standard_cap,
                ..Resources::default()
            },
            &cancel,
        )
        .unwrap();

    // Hold 832 MiB on the 1536 MiB Standard budget so a second etcd decode (832 MiB) must queue.
    let held = global_pool()
        .acquire_blocking(
            Resources {
                bytes: 832 * MIB,
                ..Resources::default()
            },
            &cancel,
        )
        .unwrap();
    let (tx, rx) = mpsc::channel();
    let staged_wait = Arc::clone(&staged);
    let cancel_run = Arc::clone(&cancel);
    let handle = std::thread::spawn(move || {
        let result = parse_etcd_bolt_metadata_from_staged_file(&staged_wait, &cancel_run)
            .map(|summary| (summary.txid, summary.key_count));
        let _ = tx.send(result);
    });
    assert!(matches!(
        rx.recv_timeout(Duration::from_millis(150)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
    drop(held);
    let queued = rx.recv_timeout(Duration::from_secs(30)).unwrap().unwrap();
    assert_eq!(queued, (3, 2058));
    handle.join().unwrap();

    // Two concurrent etcd decodes (1664 MiB > 1536 MiB) both succeed by queueing.
    let mut handles = Vec::new();
    for _ in 0..2 {
        let staged_clone = Arc::clone(&staged);
        let cancel_clone = Arc::clone(&cancel);
        handles.push(std::thread::spawn(move || {
            let summary =
                parse_etcd_bolt_metadata_from_staged_file(&staged_clone, &cancel_clone).unwrap();
            (summary.txid, summary.key_count)
        }));
    }
    for handle in handles {
        assert_eq!(handle.join().unwrap(), (3, 2058));
    }

    // Cancel while queued waiting for quota must return Cancelled promptly.
    let held = global_pool()
        .acquire_blocking(
            Resources {
                bytes: 832 * MIB,
                ..Resources::default()
            },
            &cancel,
        )
        .unwrap();
    let cancel_wait = Arc::new(AtomicBool::new(false));
    let cancel_flag = Arc::clone(&cancel_wait);
    let staged_cancel = Arc::clone(&staged);
    let (ctx, crx) = mpsc::channel();
    let cancel_handle = std::thread::spawn(move || {
        let result = decode_staged_file(&staged_cancel, BoltReadMode::EtcdMetadata, &cancel_flag);
        let _ = ctx.send(result.map(|_| ()));
    });
    assert!(matches!(
        crx.recv_timeout(Duration::from_millis(100)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
    cancel_wait.store(true, Ordering::Release);
    let cancelled = crx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(cancelled, Err(BoltReadError::Cancelled)));
    cancel_handle.join().unwrap();
    drop(held);
    drop(staged);
    assert_eq!(std::fs::read_dir(workspace.path()).unwrap().count(), 0);
}

#[test]
fn read_and_parse_streams_etcd_backend_and_cleans_workspace_on_all_outcomes() {
    let _gate = POOL_GATE.lock().unwrap_or_else(|p| p.into_inner());
    let workspace = workspace();
    let case_root = workspace.path();
    let source_dir = case_root.join("k8s-src");
    let etcd_path = source_dir.join("var/lib/etcd/member/snap/db");
    std::fs::create_dir_all(etcd_path.parent().unwrap()).unwrap();
    let good_bytes = fixture();
    let mut bad_bytes = good_bytes.clone();
    bad_bytes[72] ^= 1;
    bad_bytes[4096 + 72] ^= 1;
    std::fs::write(&etcd_path, &good_bytes).unwrap();

    let case_conn =
        persistence_sqlite::CaseWriteSession::open_or_create(&case_root.join("app.db")).unwrap();
    case_conn.run_migrations().unwrap();
    let case_id = domain::CaseId("case-bolt-stream".into());
    persistence_sqlite::repositories::CaseRepo::new(&case_conn)
        .create(&domain::CaseMeta {
            id: case_id.clone(),
            name: "bolt-stream".into(),
            number: None,
            examiner: None,
            notes: None,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        })
        .unwrap();
    let source = domain::DataSource {
        id: domain::DataSourceId("src-bolt".into()),
        name: "src-bolt".into(),
        kind: domain::DataSourceKind::LogicalDirectory,
        source_path: source_dir.clone(),
        imported_at: chrono::Utc::now(),
        provenance: domain::DataSourceProvenance::unknown(),
    };
    let mut storage = persistence_source::control::source_storage(&source.id.0, None, None);
    storage.import_state = "ready".into();
    persistence_sqlite::repositories::DataSourceRepo::new(&case_conn)
        .insert_with_storage(&case_id, &source, &storage)
        .unwrap();
    let source_conn = persistence_source::control::open_source_db(case_root, &source.id).unwrap();
    persistence_source::repositories::DataSourceRepo::new(&source_conn)
        .upsert_source_local_metadata(&case_id, &source)
        .unwrap();
    let entry = domain::FileEntry {
        id: domain::FileEntryId("etcd-db".into()),
        parent_id: None,
        data_source_id: source.id.clone(),
        path: "var/lib/etcd/member/snap/db".into(),
        name: "db".into(),
        entry_type: domain::EntryType::File,
        size: Some(good_bytes.len() as u64),
        ext: None,
        deleted: false,
        hidden: false,
        system: false,
        encrypted: false,
        read_only: true,
        archive: false,
        unix_mode: Some(0o600),
        created_at: None,
        modified_at: None,
        accessed_at: None,
        changed_at: None,
        hash_sha256: None,
    };
    persistence_source::repositories::FileRepo::new(&source_conn)
        .insert_batch(std::slice::from_ref(&entry))
        .unwrap();
    let store = persistence_source::runtime::open_store_for_write(&source_conn)
        .unwrap()
        .unwrap();
    let digest_hex = hex::encode(Sha256::digest(&good_bytes));
    let acq = domain::structure::AcquisitionId::new("acq-bolt").unwrap();
    let rev = persistence_sqlite::repositories::SourceRevisionRepo::new(&case_conn)
        .bind(
            &case_id.0,
            &source.id.0,
            &domain::structure::SourceRevisionContent::observed(
                acq,
                good_bytes.len() as u64,
                Some(digest_hex.clone()),
            ),
            true,
        )
        .unwrap();
    persistence_source::store::replace_source_generation(
        &store,
        &source.id.0,
        "import",
        &digest_hex,
    )
    .unwrap();
    let key = persistence_source::test_fixtures::encode_key(
        "projection",
        &[persistence_source::test_fixtures::KeyPart::Text(
            source.id.0.clone(),
        )],
    )
    .unwrap();
    store
        .write_envelope(
            persistence_source::test_fixtures::KeyspaceName::Meta,
            key,
            &persistence_source::test_fixtures::VersionedEnvelope::new(
                "source_projection_complete",
                1,
                format!("projection:{}", source.id.0),
                &source.id.0,
                1,
                source.id.0.as_bytes().to_vec(),
            ),
            persistence_source::store::PersistMode::SyncAll,
        )
        .unwrap();
    drop(store);
    let scope = evidence_access::source_runtime::acquire_catalog_scope(&case_conn, case_root, &rev)
        .unwrap();
    let mut ctx = evidence_access::file_service::SourceReadContext::new_bound(
        &source_conn,
        &case_conn,
        case_root,
        scope,
    )
    .unwrap();
    let artifact = KubernetesMemberArtifact {
        data_source_id: source.id.clone(),
        file_id: entry.id,
        path: entry.path,
        kind: KubernetesArtifactKind::EtcdBackend,
        size: good_bytes.len() as u64,
        deleted: false,
        encrypted: false,
    };
    let (parsed, digest) =
        read_and_parse(&mut ctx, case_root, &artifact, &AtomicBool::new(false)).unwrap();
    assert_eq!(digest, digest_hex);
    assert!(matches!(
        parsed,
        Some(KubernetesParsedArtifact::EtcdBackend(summary)) if summary.key_count == 2058
    ));
    let bolt_dir = case_root.join("derived/parser-inputs/bolt");
    assert_eq!(std::fs::read_dir(&bolt_dir).unwrap().count(), 0);

    let err = read_and_parse(&mut ctx, case_root, &artifact, &AtomicBool::new(true)).unwrap_err();
    assert!(matches!(
        err,
        source_reconstruction::cluster_service::ClusterServiceError::Cancelled
    ));
    assert_eq!(std::fs::read_dir(&bolt_dir).unwrap().count(), 0);

    std::fs::write(&etcd_path, &bad_bytes).unwrap();
    let err = read_and_parse(&mut ctx, case_root, &artifact, &AtomicBool::new(false)).unwrap_err();
    assert!(matches!(
        err,
        source_reconstruction::cluster_service::ClusterServiceError::KubernetesParser(
            source_reconstruction::cluster_service::KubernetesParserError::Bolt(
                BoltReadError::Decode
            )
        )
    ));
    assert_eq!(std::fs::read_dir(&bolt_dir).unwrap().count(), 0);
}
