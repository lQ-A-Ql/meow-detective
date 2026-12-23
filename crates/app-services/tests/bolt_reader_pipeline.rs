use evidence_access::bolt_reader_service::{
    decode, decode_staged_file, BoltReadError, BoltReadMode,
};
use sha2::{Digest, Sha256};
use source_reconstruction::cluster_service::{
    parse_etcd_bolt_metadata_from_staged_file, parse_kubernetes_artifact_in_workspace,
    read_and_parse, KubernetesArtifactKind, KubernetesMemberArtifact, KubernetesParsedArtifact,
};
use std::io::Write;
use std::sync::atomic::AtomicBool;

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
    let workspace = workspace();
    let cancel = AtomicBool::new(false);
    let bytes = fixture();
    let images = decode(
        workspace.path(),
        &bytes,
        BoltReadMode::ContainerdImages,
        &cancel,
    )
    .unwrap();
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
    let parsed = parse_kubernetes_artifact_in_workspace(
        KubernetesArtifactKind::EtcdBackend,
        &bytes,
        workspace.path(),
        &cancel,
    )
    .unwrap()
    .unwrap();
    let KubernetesParsedArtifact::EtcdBackend(summary) = parsed else {
        panic!("etcd summary")
    };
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
    let workspace = workspace();
    let mut bytes = fixture();
    bytes[72] ^= 1;
    bytes[4096 + 72] ^= 1;
    assert!(matches!(
        decode(
            workspace.path(),
            &bytes,
            BoltReadMode::ContainerdImages,
            &AtomicBool::new(false)
        ),
        Err(BoltReadError::Decode)
    ));
    assert!(matches!(
        decode(
            workspace.path(),
            &fixture(),
            BoltReadMode::EtcdMetadata,
            &AtomicBool::new(true)
        ),
        Err(BoltReadError::Cancelled)
    ));
    assert_eq!(std::fs::read_dir(workspace.path()).unwrap().count(), 0);
}

#[test]
fn staged_file_decode_matches_buffer_decode_and_rejects_post_stage_tampering() {
    let workspace = workspace();
    let cancel = AtomicBool::new(false);
    let bytes = fixture();
    let digest: [u8; 32] = Sha256::digest(&bytes).into();
    let mut staged = tempfile::NamedTempFile::new_in(workspace.path()).unwrap();
    staged.write_all(&bytes).unwrap();
    staged.flush().unwrap();
    let path = staged.into_temp_path();

    let direct = decode(
        workspace.path(),
        &bytes,
        BoltReadMode::EtcdMetadata,
        &cancel,
    )
    .unwrap();
    let from_file = decode_staged_file(
        path.as_ref(),
        bytes.len() as u64,
        digest,
        BoltReadMode::EtcdMetadata,
        &cancel,
    )
    .unwrap();
    assert_eq!(from_file.report(), direct.report());

    let summary = parse_etcd_bolt_metadata_from_staged_file(
        path.as_ref(),
        bytes.len() as u64,
        digest,
        &cancel,
    )
    .unwrap();
    assert_eq!(summary.txid, 3);
    assert_eq!(summary.key_count, 2058);

    let mut tampered = bytes;
    tampered[0] ^= 0xff;
    std::fs::write(&*path, &tampered).unwrap();
    assert!(matches!(
        decode_staged_file(
            path.as_ref(),
            tampered.len() as u64,
            digest,
            BoltReadMode::EtcdMetadata,
            &cancel,
        ),
        Err(BoltReadError::InputChanged)
    ));
    drop(path);
    assert_eq!(std::fs::read_dir(workspace.path()).unwrap().count(), 0);
}

#[test]
fn read_and_parse_streams_etcd_backend_and_cleans_workspace_on_all_outcomes() {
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
