//! Nonblocking source epochs, checked again at SQLite transaction publication.
use evidence_core::SharedReaderFactory;
use std::{
    collections::HashMap,
    io,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, LazyLock, Mutex, Weak,
    },
};

type Key = (String, String);
static EPOCHS: LazyLock<Mutex<HashMap<Key, Weak<ScopeEpoch>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

#[derive(Default)]
struct ScopeEpoch {
    owner: AtomicU64,
    revocation: AtomicU64,
}

#[derive(Clone)]
pub struct SourceReadLease {
    revision: domain::structure::RevisionReadLease,
    generation: Option<domain::structure::RevisionReadLease>,
}

impl SourceReadLease {
    pub fn acquire(case_id: &str, source_id: &str) -> Self {
        Self {
            revision: domain::structure::RevisionReadLease::acquire(case_id, source_id),
            generation: Some(domain::structure::RevisionReadLease::acquire_generation(
                case_id, source_id,
            )),
        }
    }

    pub(super) fn acquire_published(case_id: &str, source_id: &str) -> Self {
        Self {
            revision: domain::structure::RevisionReadLease::acquire_generation(case_id, source_id),
            generation: None,
        }
    }

    pub fn validate(&self) -> io::Result<()> {
        if !self.revision.is_current()
            || self
                .generation
                .as_ref()
                .is_some_and(|generation| !generation.is_current())
        {
            return Err(io::Error::other(SourceInvalidated));
        }
        Ok(())
    }

    pub(super) fn acquire_physical(case_id: &str, source_id: &str) -> Self {
        Self {
            revision: domain::structure::RevisionReadLease::acquire(case_id, source_id),
            generation: None,
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("Evidence source scope changed or is no longer available")]
pub struct SourceInvalidated;

#[derive(Clone)]
pub struct SourcePublicationLease {
    case_id: String,
    source_id: String,
    scope: Arc<ScopeEpoch>,
    owner: u64,
    revocation: u64,
    factory: Option<SharedReaderFactory>,
    read_scope: Option<super::read_scope::SourceReadScope>,
    pool: Arc<Mutex<Option<crate::resource_budget::ResourcePool>>>,
    receipts: Vec<Arc<super::verification::ValidatedReceipt>>,
    revision: domain::structure::RevisionReadLease,
}

impl std::fmt::Debug for SourcePublicationLease {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SourcePublicationLease")
            .field("current", &self.validate_epoch().is_ok())
            .finish_non_exhaustive()
    }
}

impl SourcePublicationLease {
    pub fn acquire(case_id: &str, source_id: &str, factory: SharedReaderFactory) -> Self {
        Self::acquire_basis(case_id, source_id, Some(factory), None)
    }

    /// Published-scope consumers share the current source owner and its revocation epoch.
    pub fn acquire_verified_scope(scope: super::read_scope::SourceReadScope) -> io::Result<Self> {
        scope.validate_full()?;
        let reference = scope.source().clone();
        let lease =
            Self::acquire_basis(&reference.case_id, &reference.source_id, None, Some(scope));
        lease.validate()?;
        Ok(lease)
    }

    pub fn require_scope(&self, expected: &super::read_scope::SourceReadScope) -> io::Result<()> {
        if self.case_id != expected.source().case_id
            || self.source_id != expected.source().source_id
            || self.read_scope.as_ref().is_none_or(|scope| {
                super::read_scope::binding_for_scope(scope)
                    != super::read_scope::binding_for_scope(expected)
            })
        {
            return Err(io::Error::other(SourceInvalidated));
        }
        self.validate_epoch()
    }

    fn acquire_basis(
        case_id: &str,
        source_id: &str,
        factory: Option<SharedReaderFactory>,
        read_scope: Option<super::read_scope::SourceReadScope>,
    ) -> Self {
        let mut epochs = EPOCHS.lock().unwrap_or_else(|p| p.into_inner());
        epochs.retain(|_, value| value.strong_count() > 0);
        let key = (case_id.into(), source_id.into());
        let scope = epochs.get(&key).and_then(Weak::upgrade).unwrap_or_default();
        let owner = if read_scope.is_some() {
            scope.owner.load(Ordering::Acquire)
        } else {
            scope.owner.fetch_add(1, Ordering::AcqRel).wrapping_add(1)
        };
        let revocation = scope.revocation.load(Ordering::Acquire);
        epochs.insert(key, Arc::downgrade(&scope));
        Self {
            case_id: case_id.into(),
            source_id: source_id.into(),
            scope,
            owner,
            revocation,
            factory,
            read_scope,
            pool: Arc::new(Mutex::new(None)),
            receipts: Vec::new(),
            revision: domain::structure::RevisionReadLease::acquire(case_id, source_id),
        }
    }

    pub fn bind_pool(&self, pool: crate::resource_budget::ResourcePool) {
        if let Some(factory) = &self.factory {
            factory.bind_reader_scope(Arc::new(super::resources::WorkspaceAdmission(pool.clone())));
        }
        *self.pool.lock().unwrap_or_else(|p| p.into_inner()) = Some(pool);
    }
    pub fn resource_pool(&self) -> crate::resource_budget::ResourcePool {
        self.pool
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
            .unwrap_or_else(|| crate::resource_budget::global_pool().clone())
    }
    pub fn reader_memory_bound(&self) -> u64 {
        self.factory
            .as_ref()
            .map_or(0, |factory| factory.reader_memory_bound())
    }
    pub fn validate(&self) -> io::Result<()> {
        self.validate_epoch()?;
        if let Some(factory) = &self.factory {
            factory.validate_snapshot()?;
        }
        if let Some(scope) = &self.read_scope {
            scope.validate_full()?;
        }
        for receipt in &self.receipts {
            receipt.validate()?;
        }
        self.validate_epoch()
    }

    pub fn with_receipt(
        mut self,
        receipt: Arc<super::verification::ValidatedReceipt>,
    ) -> io::Result<Self> {
        self.validate()?;
        if receipt.receipt().source_revision.case_id != self.case_id
            || receipt.receipt().source_revision.source_id != self.source_id
        {
            return Err(io::Error::other(
                "verification receipt belongs to another publication source",
            ));
        }
        receipt.validate()?;
        self.receipts.push(receipt);
        Ok(self)
    }

    pub fn validate_epoch(&self) -> io::Result<()> {
        if let Some(scope) = &self.read_scope {
            scope.validate_epoch()?;
        }
        for receipt in &self.receipts {
            receipt.validate_epoch()?;
        }
        if !self.revision.is_current() {
            return Err(io::Error::other(SourceInvalidated));
        }
        if !self.owns_failure_state()
            || self.scope.revocation.load(Ordering::Acquire) != self.revocation
        {
            return Err(io::Error::other(SourceInvalidated));
        }
        Ok(())
    }

    /// Exclusive last owners retain failure ownership after revocation.
    /// Shared scope consumers retain it only while their source scope is current.
    pub fn owns_failure_state(&self) -> bool {
        self.scope.owner.load(Ordering::Acquire) == self.owner
            && self.read_scope.as_ref().is_none_or(|scope| {
                self.revision.is_current()
                    && self.scope.revocation.load(Ordering::Acquire) == self.revocation
                    && scope.validate_epoch().is_ok()
            })
    }

    pub fn failure_fence_connection<'a>(
        &self,
        connection: &'a rusqlite::Connection,
    ) -> SourcePublicationFence<'a> {
        SourcePublicationFence::install(connection, self.clone(), |lease| {
            !lease.owns_failure_state()
        })
    }

    /// Only for a connection owned by this operation, with no pre-existing hook.
    /// The commit hook must not query SQLite or emit application events.
    pub fn fence_connection<'a>(
        &self,
        connection: &'a rusqlite::Connection,
    ) -> SourcePublicationFence<'a> {
        SourcePublicationFence::install(connection, self.clone(), |lease| {
            lease.validate_epoch().is_err()
                || lease
                    .factory
                    .as_ref()
                    .is_some_and(|factory| factory.validate_snapshot().is_err())
        })
    }
}

enum PublicationHook {
    Publication {
        lease: SourcePublicationLease,
        rollback: fn(&SourcePublicationLease) -> bool,
    },
    Guards(Vec<super::publication_guard::SourcePublicationGuard>),
}

/// SQLite keeps one commit hook per connection. rusqlite 0.41 requires
/// `&mut Connection` to register one, but the fence is installed over shared
/// connections that stay borrowed by the caller for the publication window, so
/// the hook is registered directly. The fence owns the boxed hook and clears
/// the registration before freeing it.
// SAFETY: `data` is a live `Box<PublicationHook>` installed by
// `SourcePublicationFence::install_hook`; SQLite invokes the callback on the
// connection's thread while the fence is alive.
unsafe extern "C" fn commit_hook_callback(data: *mut std::ffi::c_void) -> std::ffi::c_int {
    // SAFETY: installation keeps this pointer valid for the hook lifetime.
    let hook = unsafe { &*data.cast::<PublicationHook>() };
    // An unwind must never cross the SQLite C frame; rolling back is the safe
    // fallback if the predicate panics.
    let rollback = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match hook {
        PublicationHook::Publication { lease, rollback } => rollback(lease),
        PublicationHook::Guards(guards) => {
            guards.iter().any(|guard| guard.validate_epoch().is_err())
        }
    }))
    .unwrap_or(true);
    rollback as std::ffi::c_int
}

pub struct SourcePublicationFence<'a> {
    connection: &'a rusqlite::Connection,
    hook: *mut PublicationHook,
}

impl<'a> SourcePublicationFence<'a> {
    pub fn for_guards(
        connection: &'a rusqlite::Connection,
        guards: Vec<super::publication_guard::SourcePublicationGuard>,
    ) -> io::Result<Self> {
        if guards.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "publication requires input guards",
            ));
        }
        let case_id = &guards[0].source().case_id;
        for guard in &guards {
            if &guard.source().case_id != case_id {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "publication guards belong to different cases",
                ));
            }
            guard.validate()?;
        }
        Ok(Self::install_hook(
            connection,
            PublicationHook::Guards(guards),
        ))
    }

    fn install(
        connection: &'a rusqlite::Connection,
        lease: SourcePublicationLease,
        rollback: fn(&SourcePublicationLease) -> bool,
    ) -> Self {
        Self::install_hook(connection, PublicationHook::Publication { lease, rollback })
    }

    pub(crate) fn install_read_scope(
        connection: &'a rusqlite::Connection,
        scope: super::read_scope::SourceReadScope,
    ) -> Self {
        Self::install_hook(connection, PublicationHook::Guards(vec![scope.into()]))
    }

    pub(crate) fn install_verified_scope(
        connection: &'a rusqlite::Connection,
        scope: super::read_scope::SourceReadScope,
        failed: Arc<std::sync::atomic::AtomicBool>,
    ) -> Self {
        Self::install_hook(
            connection,
            PublicationHook::Guards(vec![
                super::publication_guard::SourcePublicationGuard::verified(scope, failed),
            ]),
        )
    }

    fn install_hook(connection: &'a rusqlite::Connection, validation: PublicationHook) -> Self {
        let hook = Box::into_raw(Box::new(validation));
        // SAFETY: the SQLite handle is live for `'a`; the registration points at
        // `hook`, which this guard clears in Drop before freeing the allocation.
        unsafe {
            rusqlite::ffi::sqlite3_commit_hook(
                connection.handle(),
                Some(commit_hook_callback),
                hook.cast(),
            );
        }
        Self { connection, hook }
    }
}

impl Drop for SourcePublicationFence<'_> {
    fn drop(&mut self) {
        // SAFETY: Drop clears the registration installed above before freeing
        // the boxed hook; the connection is still live for `'a`.
        unsafe {
            rusqlite::ffi::sqlite3_commit_hook(
                self.connection.handle(),
                None,
                std::ptr::null_mut(),
            );
            drop(Box::from_raw(self.hook));
        }
    }
}

fn invalidate_matching(matches: impl Fn(&Key) -> bool) {
    let mut epochs = EPOCHS.lock().unwrap_or_else(|p| p.into_inner());
    epochs.retain(|key, value| {
        if let Some(current) = value.upgrade() {
            if matches(key) {
                current.revocation.fetch_add(1, Ordering::AcqRel);
            }
            true
        } else {
            false
        }
    });
}

pub fn invalidate_source(case_id: &str, source_id: &str) {
    domain::structure::revoke_source_revision(case_id, source_id);
    invalidate_matching(|key| key.0 == case_id && key.1 == source_id);
}

pub fn invalidate_case(case_id: &str) {
    domain::structure::revoke_case_revisions(case_id);
    invalidate_matching(|key| key.0 == case_id);
}

#[cfg(test)]
#[path = "../../tests/unit/source_runtime_lease.rs"]
mod tests;
