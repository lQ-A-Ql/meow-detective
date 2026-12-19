use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Weak};

use evidence_core::reader::{ReaderAdmission, ReaderAllocationScope, ReaderResourceHold};
use evidence_core::{
    EvidenceReader, EvidenceReaderFactory, RawImageReader, ReaderCapabilities, SharedReaderFactory,
};

use persistence_sqlite::test_fixtures as case_fixtures;
use persistence_sqlite::test_fixtures as publication_fixture;
use persistence_sqlite::CaseReadSession;
use persistence_sqlite::CaseWriteSession;

use crate::resource_budget::{ResourcePool, Resources, MIB};
use crate::source_runtime::read_scope::SourceReadScope;
use crate::source_runtime::resources::{BudgetedReader, ReaderBudget, ResourceRoute};

use super::{invalidate_case, invalidate_source, SourcePublicationLease};

struct RawFactory {
    path: PathBuf,
    size: u64,
    route: ResourceRoute,
    reader_bytes: u64,
    metadata: Option<Arc<dyn ReaderResourceHold>>,
}

impl EvidenceReaderFactory for RawFactory {
    fn bind_reader_scope(&self, scope: Arc<dyn ReaderAllocationScope>) {
        self.route.bind(scope);
    }
    fn reader_memory_bound(&self) -> u64 {
        self.reader_bytes
    }
    fn reader_scope(&self) -> Option<Arc<dyn ReaderAllocationScope>> {
        self.route.scope()
    }
    fn open_reader(&self) -> io::Result<Box<dyn EvidenceReader>> {
        let hold = match &self.metadata {
            Some(_) => Some(ReaderAdmission::acquire(&ReaderBudget {
                bytes: self.reader_bytes,
                handles: 1,
                route: self.route.clone(),
            })?),
            None => None,
        };
        let reader = Box::new(RawImageReader::open(&self.path)?) as Box<dyn EvidenceReader>;
        match (hold, &self.metadata) {
            (Some(hold), Some(metadata)) => Ok(Box::new(BudgetedReader {
                budget: ReaderBudget {
                    bytes: self.reader_bytes,
                    handles: 1,
                    route: self.route.clone(),
                },
                reader,
                _hold: hold,
                _metadata: metadata.clone(),
            })),
            _ => Ok(reader),
        }
    }
    fn logical_size(&self) -> u64 {
        self.size
    }
    fn preferred_read_granularity(&self) -> usize {
        512
    }
    fn capabilities(&self) -> ReaderCapabilities {
        ReaderCapabilities::default()
    }
    fn validate_snapshot(&self) -> io::Result<()> {
        if std::fs::metadata(&self.path)?.len() == self.size {
            Ok(())
        } else {
            Err(io::Error::other(super::SourceInvalidated))
        }
    }
}

fn build_factory(path: &Path, reader_bytes: u64, reserve: bool) -> SharedReaderFactory {
    let size = std::fs::metadata(path).unwrap().len();
    Arc::new(RawFactory {
        path: path.to_path_buf(),
        size,
        route: ResourceRoute::default(),
        reader_bytes,
        metadata: reserve.then(|| Arc::new(()) as Arc<dyn ReaderResourceHold>),
    })
}

fn source_file(temp: &tempfile::TempDir) -> PathBuf {
    let path = temp.path().join("source.raw");
    std::fs::write(&path, [0; 512]).unwrap();
    path
}

#[test]
fn reader_verification_uses_its_workspace_and_releases_the_memory() {
    let temp = tempfile::tempdir().unwrap();
    let path = source_file(&temp);
    let root = ResourcePool::new(Resources {
        bytes: 1536 * MIB,
        readers: 1,
        handles: 1,
        workers: 12,
        ..Default::default()
    });
    let workspace = root
        .workspace_for(
            Resources {
                bytes: 128 * MIB,
                ..Default::default()
            },
            &AtomicBool::new(false),
        )
        .unwrap();
    let factory = build_factory(&path, MIB, true);
    factory.bind_reader_scope(Arc::new(
        crate::source_runtime::resources::WorkspaceAdmission(workspace.pool()),
    ));
    let reader = factory.open_reader().unwrap();
    let proof = reader.reserve_work(256 * MIB).unwrap().unwrap();
    assert_eq!(workspace.pool().snapshot().0.bytes, 257 * MIB);
    drop(proof);
    assert_eq!(workspace.pool().snapshot().0.bytes, MIB);
    drop(reader);
    assert_eq!(workspace.pool().snapshot().0.bytes, 0);
    drop(workspace);
    assert_eq!(root.snapshot().0, Resources::default());
}

fn lease(case: &str, path: &Path) -> SourcePublicationLease {
    SourcePublicationLease::acquire(case, "source", build_factory(path, MIB, false))
}

#[test]
fn valid_case_lease_commits_output_and_removes_its_hook() {
    let temp = tempfile::tempdir().unwrap();
    let path = source_file(&temp);
    let lease = lease("case-valid-commit", &path);
    let mut session = CaseWriteSession::open_in_memory().unwrap();
    publication_fixture::create_scope_output_fixture(&session).unwrap();
    lease
        .with_case_fence(&mut session, |session| {
            session.with_immediate_tx(|tx| publication_fixture::record_scope_output(tx, "valid"))
        })
        .unwrap();
    assert_eq!(
        publication_fixture::scope_outputs(&session).unwrap(),
        ["valid"]
    );
    invalidate_source("case-valid-commit", "source");
    session
        .with_immediate_tx(|tx| publication_fixture::record_scope_output(tx, "after-fence"))
        .unwrap();
    assert_eq!(
        publication_fixture::scope_outputs(&session).unwrap(),
        ["after-fence", "valid"]
    );
}

#[test]
fn source_fence_commits_valid_output_and_rolls_back_revoked_output() {
    use persistence_source::repositories::SourceMetaRepo;
    use persistence_source::SourceWriteSession;

    let temp = tempfile::tempdir().unwrap();
    let path = source_file(&temp);
    let lease = lease("source-valid-commit", &path);
    let mut session =
        SourceWriteSession::open_at_path(&temp.path().join("source.db"), "source").unwrap();
    lease
        .with_source_fence(&mut session, |session| {
            session.with_immediate_tx(|tx| SourceMetaRepo::new(tx).write("fence-output", "valid"))
        })
        .unwrap();
    assert_eq!(
        SourceMetaRepo::new(&session)
            .read("fence-output")
            .unwrap()
            .as_deref(),
        Some("valid")
    );
    let result = lease.with_source_fence(&mut session, |session| {
        session.with_immediate_tx(|tx| {
            SourceMetaRepo::new(tx).write("fence-output", "revoked")?;
            invalidate_source("source-valid-commit", "source");
            Ok::<_, persistence_sqlite::DbError>(())
        })
    });
    assert!(result.unwrap_err().is_commit_hook_rejected());
    assert!(!session.in_transaction());
    assert_eq!(
        SourceMetaRepo::new(&session)
            .read("fence-output")
            .unwrap()
            .as_deref(),
        Some("valid")
    );
    session
        .with_immediate_tx(|tx| SourceMetaRepo::new(tx).write("fence-output", "after-fence"))
        .unwrap();
    assert_eq!(
        SourceMetaRepo::new(&session)
            .read("fence-output")
            .unwrap()
            .as_deref(),
        Some("after-fence")
    );
}

#[test]
fn nested_source_fences_restore_the_outer_guard_after_inner_completion() {
    use persistence_source::repositories::SourceMetaRepo;
    use persistence_source::SourceWriteSession;

    let temp = tempfile::tempdir().unwrap();
    let path = source_file(&temp);
    let outer = lease("source-nested-outer", &path);
    let inner = lease("source-nested-inner", &path);
    let mut writer =
        SourceWriteSession::open_at_path(&temp.path().join("source.db"), "source").unwrap();
    let result: persistence_sqlite::DbResult<()> = outer.with_source_fence(&mut writer, |writer| {
        inner.with_source_fence(writer, |writer| {
            writer.with_immediate_tx(|tx| SourceMetaRepo::new(tx).write("nested-output", "inner"))
        })?;
        writer.with_immediate_tx(|tx| SourceMetaRepo::new(tx).write("nested-output", "outer"))?;
        writer.with_immediate_tx(|tx| {
            SourceMetaRepo::new(tx).write("nested-output", "revoked-outer")?;
            invalidate_source("source-nested-outer", "source");
            Ok(())
        })
    });
    assert!(result.unwrap_err().is_commit_hook_rejected());
    assert!(!writer.in_transaction());
    assert_eq!(
        SourceMetaRepo::new(&writer)
            .read("nested-output")
            .unwrap()
            .as_deref(),
        Some("outer")
    );
    writer
        .with_immediate_tx(|tx| SourceMetaRepo::new(tx).write("nested-output", "after-all-fences"))
        .unwrap();
}

#[test]
fn superseded_lease_cannot_open_or_commit() {
    let temp = tempfile::tempdir().unwrap();
    let path = source_file(&temp);
    let old = lease("case", &path);
    let _new = lease("case", &path);
    let mut session = CaseWriteSession::open_in_memory().unwrap();
    publication_fixture::create_scope_output_fixture(&session).unwrap();
    let result = old.with_case_fence(&mut session, |session| {
        session.with_immediate_tx(|tx| {
            publication_fixture::record_scope_output(tx, "superseded")?;
            assert!(old.validate().is_err());
            Ok::<_, persistence_sqlite::DbError>(())
        })
    });
    assert!(result.unwrap_err().is_commit_hook_rejected());
    assert!(!session.in_transaction());
    assert!(publication_fixture::scope_outputs(&session)
        .unwrap()
        .is_empty());
}

#[test]
fn physical_change_between_begin_and_commit_rolls_back_output() {
    let temp = tempfile::tempdir().unwrap();
    let path = source_file(&temp);
    let lease = lease("case", &path);
    let mut session = CaseWriteSession::open_in_memory().unwrap();
    publication_fixture::create_scope_output_fixture(&session).unwrap();
    let result = lease.with_case_fence(&mut session, |session| {
        session.with_immediate_tx(|tx| {
            publication_fixture::record_scope_output(tx, "physical-change")?;
            std::fs::write(&path, [0; 1024]).unwrap();
            Ok::<_, persistence_sqlite::DbError>(())
        })
    });
    assert!(result.unwrap_err().is_commit_hook_rejected());
    assert!(!session.in_transaction());
    assert!(publication_fixture::scope_outputs(&session)
        .unwrap()
        .is_empty());
}

#[test]
fn invalidation_inside_sql_callback_never_waits_for_the_current_publisher() {
    let temp = tempfile::tempdir().unwrap();
    let path = source_file(&temp);
    let lease = lease("case", &path);
    let mut session = CaseWriteSession::open_in_memory().unwrap();
    publication_fixture::create_scope_output_fixture(&session).unwrap();
    publication_fixture::on_first_scope_output(&session, || {
        invalidate_source("case", "source");
    })
    .unwrap();
    let result = lease.with_case_fence(&mut session, |session| {
        session.with_immediate_tx(|tx| publication_fixture::record_scope_output(tx, "retired"))
    });
    assert!(result.unwrap_err().is_commit_hook_rejected());
    assert!(lease.validate().is_err());
    assert!(!session.in_transaction());
    assert!(publication_fixture::scope_outputs(&session)
        .unwrap()
        .is_empty());
}

#[test]
fn invalidation_scopes_to_one_case_and_prunes_dropped_epochs() {
    let temp = tempfile::tempdir().unwrap();
    let path = source_file(&temp);
    let first = lease("case-a", &path);
    let second = lease("case-b", &path);
    invalidate_case("case-a");
    assert!(first.validate().is_err());
    assert!(second.validate().is_ok());
    drop(first);
    let epochs = super::EPOCHS.lock().unwrap_or_else(|p| p.into_inner());
    let key = ("case-a".to_string(), "source".to_string());
    assert!(epochs.get(&key).and_then(Weak::upgrade).is_none());
}

#[test]
fn superseded_failure_cannot_overwrite_newer_ready_after_new_lease_drops() {
    let temp = tempfile::tempdir().unwrap();
    let path = source_file(&temp);
    let old = lease("case", &path);
    let new = lease("case", &path);
    assert!(!old.owns_failure_state());
    drop(new);
    assert!(!old.owns_failure_state());
    let mut session = CaseWriteSession::open_in_memory().unwrap();
    publication_fixture::create_state_output_fixture(&session).unwrap();
    let result = old.with_case_failure_fence(&mut session, |session| {
        session.with_immediate_tx(|tx| publication_fixture::mark_state_output_failed(tx))
    });
    assert!(result.unwrap_err().is_commit_hook_rejected());
    assert!(!session.in_transaction());
    assert_eq!(
        publication_fixture::state_output(&session).unwrap(),
        "ready"
    );
}

#[test]
fn bound_workspace_pool_carries_reader_allocation_until_reader_drops() {
    use std::io::Read;
    let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-workspaces/kernel-reader-resources");
    std::fs::create_dir_all(&parent).unwrap();
    let temp = tempfile::tempdir_in(parent).unwrap();
    let path = source_file(&temp);
    let expected = std::fs::read(&path).unwrap();
    let factory = build_factory(&path, 128 * MIB, true);
    let lease = SourcePublicationLease::acquire("case", "source", factory.clone());
    let root = ResourcePool::new(Resources {
        bytes: 1536 * MIB,
        readers: 1,
        handles: 1,
        workers: 1,
        ..Default::default()
    });
    let cancel = AtomicBool::new(false);
    let workspace = root
        .workspace_for(
            Resources {
                bytes: 128 * MIB,
                ..Default::default()
            },
            &cancel,
        )
        .unwrap();
    let pool = workspace.pool();
    lease.bind_pool(pool.clone());
    let mut reader = factory.open_reader().unwrap();
    assert_eq!(pool.snapshot().0.bytes, 128 * MIB);
    assert_eq!(pool.snapshot().0.readers, 1);
    assert_eq!(pool.snapshot().0.handles, 1);
    drop(workspace);
    assert!(!pool.active());
    assert!(
        matches!(factory.open_reader_with_cancel(&cancel), Err(error) if error.kind() == io::ErrorKind::Interrupted)
    );
    assert!(!cancel.load(std::sync::atomic::Ordering::Acquire));
    assert_eq!(root.snapshot().0.bytes, 128 * MIB);
    drop(lease);
    drop(factory);
    assert_eq!(root.snapshot().0.bytes, 128 * MIB);
    let mut actual = Vec::new();
    reader.read_to_end(&mut actual).unwrap();
    assert_eq!(actual, expected);
    drop(reader);
    assert_eq!(pool.snapshot().0, Resources::default());
    assert_eq!(root.snapshot().0, Resources::default());
}

fn captured_raw_content(
    path: &Path,
    acquisition: &str,
) -> domain::structure::SourceRevisionContent {
    use domain::structure::{canonical_identity_digest, AcquisitionId, SourceRevisionContent};
    use sha2::{Digest, Sha256};

    let bytes = std::fs::read(path).unwrap();
    let metadata = canonical_identity_digest(
        "physical-source-metadata-v2",
        &(
            path.canonicalize().unwrap(),
            bytes.len() as u64,
            crate::source_runtime::read_scope::physical_file_identity(path).unwrap(),
        ),
    )
    .unwrap();
    SourceRevisionContent::captured(
        AcquisitionId::new(acquisition).unwrap(),
        bytes.len() as u64,
        Some(format!("metadata-v2:{metadata}")),
        hex::encode(Sha256::digest(&bytes)),
    )
}

fn verified_scope_fixture() -> (tempfile::TempDir, domain::structure::SourceRevisionRef) {
    use persistence_sqlite::repositories::SourceRevisionRepo;

    let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-workspaces/source-publication-scope");
    std::fs::create_dir_all(&parent).unwrap();
    let root = tempfile::tempdir_in(parent).unwrap();
    let path = root.path().join("source.raw");
    let bytes = b"actual RAW bytes for concurrent verified scope publication";
    std::fs::write(&path, bytes).unwrap();
    let connection = CaseWriteSession::open_or_create(&root.path().join("app.db")).unwrap();
    connection.run_migrations().unwrap();
    let case_id = format!(
        "scope:{}",
        root.path().file_name().unwrap().to_str().unwrap()
    );
    case_fixtures::insert_case(&connection, &case_id, "Scope publication").unwrap();
    case_fixtures::insert_source(
        &connection,
        &case_id,
        "source",
        "scope input",
        "raw",
        path.to_str().unwrap(),
    )
    .unwrap();
    publication_fixture::create_scope_output_fixture(&connection).unwrap();
    let source = SourceRevisionRepo::new(&connection)
        .bind(
            &case_id,
            "source",
            &captured_raw_content(&path, "scope-acquisition"),
            true,
        )
        .unwrap();
    (root, source)
}

#[test]
fn nested_scope_and_lease_fences_restore_the_outer_guard_after_inner_completion() {
    type TestResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;

    let (root, source) = verified_scope_fixture();
    let scope = SourceReadScope::acquire_physical(root.path(), &source).unwrap();
    let lease = SourcePublicationLease::acquire_verified_scope(scope.clone()).unwrap();
    let mut writer = CaseWriteSession::open_existing(&root.path().join("app.db")).unwrap();
    let result: TestResult = scope.with_case_fence(&mut writer, |writer| {
        lease.with_case_fence(writer, |writer| {
            writer.with_immediate_tx(|tx| publication_fixture::record_scope_output(tx, "inner"))
        })?;
        let _replacement = SourcePublicationLease::acquire(
            &source.case_id,
            &source.source_id,
            build_factory(&root.path().join("source.raw"), 0, false),
        );
        assert!(lease.validate().is_err());
        writer.with_immediate_tx(|tx| publication_fixture::record_scope_output(tx, "outer"))?;
        writer.with_immediate_tx(|tx| {
            publication_fixture::record_scope_output(tx, "revoked-outer")?;
            invalidate_source(&source.case_id, &source.source_id);
            Ok::<_, persistence_sqlite::DbError>(())
        })?;
        Ok(())
    });
    let error = result.unwrap_err();
    assert!(error
        .downcast_ref::<persistence_sqlite::DbError>()
        .expect("database commit rejection")
        .is_commit_hook_rejected());
    assert!(!writer.in_transaction());
    assert_eq!(
        publication_fixture::scope_outputs(&writer).unwrap(),
        ["inner", "outer"]
    );
    writer
        .with_immediate_tx(|tx| publication_fixture::record_scope_output(tx, "after-all-fences"))
        .unwrap();
}

#[test]
fn nested_inner_lease_rejection_is_enforced_while_the_outer_scope_is_valid() {
    type TestResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;

    let (root, source) = verified_scope_fixture();
    let scope = SourceReadScope::acquire_physical(root.path(), &source).unwrap();
    let lease = SourcePublicationLease::acquire_verified_scope(scope.clone()).unwrap();
    let mut writer = CaseWriteSession::open_existing(&root.path().join("app.db")).unwrap();
    let result: TestResult = scope.with_case_fence(&mut writer, |writer| {
        lease.with_case_fence(writer, |writer| {
            writer.with_immediate_tx(|tx| {
                publication_fixture::record_scope_output(tx, "stale-inner")?;
                let _replacement = SourcePublicationLease::acquire(
                    &source.case_id,
                    &source.source_id,
                    build_factory(&root.path().join("source.raw"), 0, false),
                );
                assert!(lease.validate().is_err());
                scope.validate_full().unwrap();
                Ok::<_, persistence_sqlite::DbError>(())
            })
        })?;
        Ok(())
    });
    let error = result.unwrap_err();
    assert!(error
        .downcast_ref::<persistence_sqlite::DbError>()
        .expect("database commit rejection")
        .is_commit_hook_rejected());
    assert!(publication_fixture::scope_outputs(&writer)
        .unwrap()
        .is_empty());
    assert!(!writer.in_transaction());
    scope.validate_full().unwrap();
}

#[test]
fn concurrent_verified_scope_consumers_share_the_owner_and_commit_independent_outputs() {
    let (root, source) = verified_scope_fixture();
    let scopes = (0..3)
        .map(|_| {
            SourceReadScope::acquire_physical(root.path(), &source)
                .unwrap()
                .with_backing_files(&[root.path().join("source.raw")])
                .unwrap()
        })
        .collect::<Vec<_>>();
    let barrier = Arc::new(std::sync::Barrier::new(scopes.len()));
    let leases = std::thread::scope(|threads| {
        let workers = ["graph", "search", "artifacts"]
            .into_iter()
            .zip(scopes)
            .map(|(activity, scope)| {
                let barrier = Arc::clone(&barrier);
                let path = root.path().join("app.db");
                threads.spawn(move || {
                    barrier.wait();
                    let lease = SourcePublicationLease::acquire_verified_scope(scope);
                    barrier.wait();
                    let lease = lease.unwrap();
                    lease.validate().unwrap();
                    let mut writer = CaseWriteSession::open_existing(&path).unwrap();
                    lease
                        .with_case_fence(&mut writer, |writer| {
                            writer.with_immediate_tx(|tx| {
                                publication_fixture::record_scope_output(tx, activity)
                            })
                        })
                        .unwrap();
                    lease.validate().unwrap();
                    lease
                })
            })
            .collect::<Vec<_>>();
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect::<Vec<_>>()
    });
    let connection = CaseReadSession::open(&root.path().join("app.db")).unwrap();
    assert_eq!(
        publication_fixture::scope_outputs(&connection).unwrap(),
        ["artifacts", "graph", "search"]
    );
    for lease in &leases {
        lease.validate().unwrap();
        assert!(lease.owns_failure_state());
    }
    invalidate_source(&source.case_id, &source.source_id);
    assert!(leases.iter().all(|lease| lease.validate().is_err()));
    assert!(leases.iter().all(|lease| !lease.owns_failure_state()));
}

#[test]
fn shared_verified_scope_leases_reject_a_replaced_revision_and_an_exclusive_new_owner() {
    use persistence_sqlite::repositories::SourceRevisionRepo;

    let (root, source) = verified_scope_fixture();
    let scope = SourceReadScope::acquire_physical(root.path(), &source).unwrap();
    let first = SourcePublicationLease::acquire_verified_scope(scope.clone()).unwrap();
    let second = SourcePublicationLease::acquire_verified_scope(scope.clone()).unwrap();
    first.validate().unwrap();
    second.validate().unwrap();
    let path = root.path().join("source.raw");
    let bytes = b"actual replacement RAW content";
    std::fs::write(&path, bytes).unwrap();
    let connection = CaseWriteSession::open_existing(&root.path().join("app.db")).unwrap();
    let current = SourceRevisionRepo::new(&connection)
        .bind(
            &source.case_id,
            &source.source_id,
            &captured_raw_content(&path, "replacement-acquisition"),
            true,
        )
        .unwrap();
    assert!(first.validate().is_err());
    assert!(second.validate().is_err());
    assert!(!first.owns_failure_state());
    assert!(!second.owns_failure_state());
    assert!(SourcePublicationLease::acquire_verified_scope(scope).is_err());
    let scope = SourceReadScope::acquire_physical(root.path(), &current).unwrap();
    let shared = SourcePublicationLease::acquire_verified_scope(scope).unwrap();
    shared.validate().unwrap();
    let exclusive = SourcePublicationLease::acquire(
        &source.case_id,
        &source.source_id,
        build_factory(&path, 0, false),
    );
    assert!(!shared.owns_failure_state());
    assert!(shared.validate().is_err());
    exclusive.validate().unwrap();
    drop(exclusive);
    assert!(shared.validate().is_err());
}
