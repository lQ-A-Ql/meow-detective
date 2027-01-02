use crate::catalog_fixture::Fixture;
use domain::structure::StructureSubmission;
use persistence_source::{
    runtime::open_source_store_at_path,
    store::{PersistMode, ScanDirection},
    test_fixtures::{encode_key, KeyPart, KeyspaceName, WriteAction},
};
use persistence_sqlite::{
    repositories::{ArchiveSeal, EvidenceLineageRepo, LedgerRepo, ProjectionSession},
    test_fixtures::{before_archive_registration, observe_assertion_inserts},
};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use structure_runtime::structure_runtime::{
    published_source_seed, register_published_catalog, run_with_projection_lease, source_scope_id,
    ExecutableRegistry, RuntimeStart,
};

#[test]
fn missing_namespace_record_during_summary_aborts_publication() {
    publish_with_missing_record(false);
}

#[test]
fn missing_namespace_record_during_registration_aborts_publication() {
    publish_with_missing_record(true);
}

fn remove_record(path: &Path, scope: String, changed: &AtomicBool) {
    let store = open_source_store_at_path(path).unwrap();
    let key = encode_key(
        "lineage.record.v1",
        &[KeyPart::Text(scope), KeyPart::U64(1)],
    )
    .unwrap();
    let db = store.database();
    assert!(db
        .read_snapshot()
        .contains_key(KeyspaceName::Meta, &key)
        .unwrap());
    db.write_batch(
        &[WriteAction::Delete {
            keyspace: KeyspaceName::Meta,
            key: key.clone(),
        }],
        PersistMode::SyncAll,
    )
    .unwrap();
    assert!(!db
        .read_snapshot()
        .contains_key(KeyspaceName::Meta, &key)
        .unwrap());
    changed.store(true, Ordering::Release);
}

fn publish_with_missing_record(at_registration: bool) {
    let mut fixture = Fixture::new();
    let input = fixture.observed_directory("namespace-archive");
    let mut request = fixture.request(vec![input.capture]);
    request.resource_policy.page_rows = 1;
    let owner = fixture.running(&request, "archive-publication");
    let root = fixture.root.path();
    let changed = Arc::new(AtomicBool::new(false));
    let done = Arc::clone(&changed);
    let path = root.join("lineage.fjall");
    if at_registration {
        before_archive_registration(&fixture.connection, move |key| {
            remove_record(&path, key, &done)
        })
        .unwrap();
    } else {
        observe_assertion_inserts(&mut fixture.connection, move || {
            if done.load(Ordering::Acquire) || !path.join("version").is_file() {
                return;
            }
            let store = open_source_store_at_path(&path).unwrap();
            let prefix = encode_key("lineage.prepared.v1", &[]).unwrap();
            let entries = store
                .database()
                .read_snapshot()
                .keyset(KeyspaceName::Meta, &prefix, None, ScanDirection::Forward, 1)
                .unwrap();
            if let Some(first) = entries.first() {
                let seal: ArchiveSeal = serde_json::from_slice(&first.value).unwrap();
                assert_eq!(seal.kind, "namespace");
                remove_record(&path, seal.storage_key, &done);
            }
        })
        .unwrap();
    }
    let mut registry = ExecutableRegistry::new(8).unwrap();
    register_published_catalog(&mut registry).unwrap();
    let scope = source_scope_id(&request).unwrap();
    let seeds = request
        .source_scope
        .iter()
        .map(|capture| published_source_seed(&fixture.connection, capture, &scope).unwrap())
        .collect();
    let submission = StructureSubmission::from_registered(&request).unwrap();
    let result = run_with_projection_lease(
        RuntimeStart {
            connection: &mut fixture.connection,
            case_root: root,
            request: &request,
            submission: &submission,
            registry: &registry,
            owner: &owner,
            cancel: &fixture.cancel,
        },
        seeds,
        vec![],
        ProjectionSession::DEFAULT_LEASE_MS,
    );
    assert!(changed.load(Ordering::Acquire));
    assert!(result.is_err());
    let case = &owner.key.case_id;
    let reopened = persistence_sqlite::CaseReadSession::open(&root.join("app.db")).unwrap();
    let repo = EvidenceLineageRepo::new(&reopened);
    assert!(repo.archives(case, u64::MAX).unwrap().is_empty());
    assert_eq!(repo.verify_archives(case).unwrap(), 0);
    assert!(LedgerRepo::new(&reopened).verify(Some(case)).unwrap().valid);
}
