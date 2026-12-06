use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Weak};

use evidence_core::reader::{ReaderAdmission, ReaderAllocationScope, ReaderResourceHold};
use evidence_core::{
    EvidenceReader, EvidenceReaderFactory, RawImageReader, ReaderCapabilities, SharedReaderFactory,
};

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
    let workspace = root.workspace(&AtomicBool::new(false)).unwrap();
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
fn superseded_lease_cannot_open_or_commit() {
    let temp = tempfile::tempdir().unwrap();
    let path = source_file(&temp);
    let old = lease("case", &path);
    let _new = lease("case", &path);
    let c = rusqlite::Connection::open_in_memory().unwrap();
    c.execute_batch("CREATE TABLE output(id INTEGER PRIMARY KEY)")
        .unwrap();
    let fence = old.fence_connection(&c);
    c.execute_batch("BEGIN; INSERT INTO output VALUES(1)")
        .unwrap();
    assert!(old.validate().is_err());
    assert!(c.execute_batch("COMMIT").is_err());
    assert!(c.is_autocommit());
    assert_eq!(
        c.query_row("SELECT COUNT(*) FROM output", [], |r| r.get::<_, u64>(0))
            .unwrap(),
        0
    );
    drop(fence);
}

#[test]
fn physical_change_between_begin_and_commit_rolls_back_output() {
    let temp = tempfile::tempdir().unwrap();
    let path = source_file(&temp);
    let lease = lease("case", &path);
    let c = rusqlite::Connection::open_in_memory().unwrap();
    c.execute_batch("CREATE TABLE output(id INTEGER PRIMARY KEY)")
        .unwrap();
    let _fence = lease.fence_connection(&c);
    c.execute_batch("BEGIN; INSERT INTO output VALUES(1)")
        .unwrap();
    std::fs::write(&path, [0; 1024]).unwrap();
    assert!(c.execute_batch("COMMIT").is_err());
    assert!(c.is_autocommit());
    assert_eq!(
        c.query_row("SELECT COUNT(*) FROM output", [], |r| r.get::<_, u64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn invalidation_inside_sql_callback_never_waits_for_the_current_publisher() {
    let temp = tempfile::tempdir().unwrap();
    let path = source_file(&temp);
    let lease = lease("case", &path);
    let c = rusqlite::Connection::open_in_memory().unwrap();
    c.execute_batch("CREATE TABLE output(id INTEGER PRIMARY KEY)")
        .unwrap();
    c.create_scalar_function(
        "retire_source",
        0,
        rusqlite::functions::FunctionFlags::SQLITE_UTF8,
        move |_| {
            invalidate_source("case", "source");
            Ok(0)
        },
    )
    .unwrap();
    c.execute_batch(
        "CREATE TRIGGER retire BEFORE INSERT ON output BEGIN SELECT retire_source(); END",
    )
    .unwrap();
    let _fence = lease.fence_connection(&c);
    assert!(c.execute_batch("INSERT INTO output VALUES(1)").is_err());
    assert!(lease.validate().is_err());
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
    let c = rusqlite::Connection::open_in_memory().unwrap();
    c.execute_batch("CREATE TABLE output(state TEXT); INSERT INTO output VALUES('ready')")
        .unwrap();
    let _fence = old.failure_fence_connection(&c);
    assert!(c.execute_batch("UPDATE output SET state='failed'").is_err());
    assert_eq!(
        c.query_row("SELECT state FROM output", [], |r| r.get::<_, String>(0))
            .unwrap(),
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
    let workspace = root.workspace(&cancel).unwrap();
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
    use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;

    let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-workspaces/source-publication-scope");
    std::fs::create_dir_all(&parent).unwrap();
    let root = tempfile::tempdir_in(parent).unwrap();
    let path = root.path().join("source.raw");
    let bytes = b"actual RAW bytes for concurrent verified scope publication";
    std::fs::write(&path, bytes).unwrap();
    let connection = persistence_sqlite::open_or_create(&root.path().join("app.db")).unwrap();
    persistence_sqlite::runner::run_all(&connection).unwrap();
    let case_id = format!(
        "scope:{}",
        root.path().file_name().unwrap().to_str().unwrap()
    );
    connection
        .execute(
            "INSERT INTO cases(id,name) VALUES(?1,'Scope publication')",
            [&case_id],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO data_sources(id,case_id,name,kind,source_path)
             VALUES('source',?1,'scope input','raw',?2)",
            rusqlite::params![case_id, path.to_str().unwrap()],
        )
        .unwrap();
    connection
        .execute_batch("CREATE TABLE scope_outputs(activity TEXT PRIMARY KEY)")
        .unwrap();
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
                    let writer = persistence_sqlite::open_existing(&path).unwrap();
                    let fence = lease.fence_connection(&writer);
                    let transaction = writer.unchecked_transaction().unwrap();
                    transaction
                        .execute("INSERT INTO scope_outputs(activity) VALUES(?1)", [activity])
                        .unwrap();
                    transaction.commit().unwrap();
                    lease.validate().unwrap();
                    drop(fence);
                    lease
                })
            })
            .collect::<Vec<_>>();
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect::<Vec<_>>()
    });
    let connection = persistence_sqlite::open_existing(&root.path().join("app.db")).unwrap();
    let rows: u64 = connection
        .query_row("SELECT COUNT(*) FROM scope_outputs", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 3);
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
    use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;

    let (root, source) = verified_scope_fixture();
    let scope = SourceReadScope::acquire_physical(root.path(), &source).unwrap();
    let first = SourcePublicationLease::acquire_verified_scope(scope.clone()).unwrap();
    let second = SourcePublicationLease::acquire_verified_scope(scope.clone()).unwrap();
    first.validate().unwrap();
    second.validate().unwrap();
    let path = root.path().join("source.raw");
    let bytes = b"actual replacement RAW content";
    std::fs::write(&path, bytes).unwrap();
    let connection = persistence_sqlite::open_existing(&root.path().join("app.db")).unwrap();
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
