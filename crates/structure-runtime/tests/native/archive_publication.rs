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

#[test]
fn resident_target_exhaustion_publishes_archive_at_idle_boundary() {
    use source_kernel::resources::{
        default_cpu_budget, process_resource_policy, HostMemorySnapshot, ResourceError,
        ResourcePool, Resources, MIB,
    };

    let mut fixture = Fixture::new();
    let input = fixture.observed_directory("namespace-archive-headroom");
    let mut request = fixture.request(vec![input.capture]);
    request.resource_policy.page_rows = 1;
    let owner = fixture.running(&request, "archive-publication-headroom");
    let root = fixture.root.path();
    let exhausted = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&exhausted);
    let policy = process_resource_policy();
    let root_pool = ResourcePool::with_host_headroom(
        Resources {
            bytes: policy.root_bytes,
            metadata: policy.metadata_limit_bytes(),
            readers: u64::MAX,
            handles: u64::MAX,
            workers: u64::MAX,
            catalogs: u64::MAX,
            cpu: default_cpu_budget() as u64,
            io_domains: u64::MAX,
        },
        policy,
        Arc::new(move || {
            let resident = if flag.load(Ordering::Acquire) {
                policy.resident_target_bytes.saturating_sub(100 * MIB)
            } else {
                256 * MIB
            };
            HostMemorySnapshot {
                total_physical_bytes: Some(32 * 1024 * MIB),
                available_physical_bytes: Some(12 * 1024 * MIB),
                available_commit_bytes: Some(16 * 1024 * MIB),
                resident_bytes: Some(resident),
                private_bytes: Some(resident),
                captured_at: std::time::Instant::now(),
            }
        }),
    );
    let seen = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let trip = Arc::clone(&exhausted);
    persistence_sqlite::test_fixtures::after_activity_success(&fixture.connection, move |_| {
        if seen.fetch_add(1, Ordering::AcqRel) == 1 {
            trip.store(true, Ordering::Release);
        }
        Ok(())
    })
    .unwrap();
    let mut registry = ExecutableRegistry::new(8).unwrap();
    register_published_catalog(&mut registry).unwrap();
    let scope = source_scope_id(&request).unwrap();
    let seeds = request
        .source_scope
        .iter()
        .map(|capture| published_source_seed(&fixture.connection, capture, &scope).unwrap())
        .collect();
    let submission = StructureSubmission::from_registered(&request).unwrap();
    structure_runtime::structure_runtime::run_with_pool(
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
        &root_pool,
    )
    .unwrap();
    assert!(exhausted.load(Ordering::Acquire));
    assert!(matches!(
        root_pool.try_acquire(
            Resources {
                bytes: 40 * MIB,
                ..Default::default()
            },
            None,
        ),
        Err(ResourceError::Busy)
    ));
    let reopened = persistence_sqlite::CaseReadSession::open(&root.join("app.db")).unwrap();
    let repo = EvidenceLineageRepo::new(&reopened);
    let case = &owner.key.case_id;
    assert_eq!(repo.archives(case, u64::MAX).unwrap().len(), 1);
    assert_eq!(repo.verify_archives(case).unwrap(), 2);
    assert!(LedgerRepo::new(&reopened).verify(Some(case)).unwrap().valid);
}
