mod checkpoint;
mod cursor;
mod paging;
mod query;

use std::{path::Path, time::Duration};

use domain::{
    structure::{canonical_identity, NamespaceQuery, SourceRevisionRef},
    FileEntry,
};
use persistence_source::{
    runtime::ReadOnlySourceStorageHandle,
    store::{SourceGenerationManifest, SourceReadSnapshot},
};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use serde::{Deserialize, Serialize};

use super::read_scope::SourceReadScope;
use cursor::CursorBook;
use query::IndexedQuery;

pub use checkpoint::NamespaceCheckpoint;
pub const FILE_NAMESPACE_ORDERING_ID: &str = "file-namespace-native-v1";
pub const FILE_NAMESPACE_PROJECTION: &str = "file-entry";
pub const MAX_NAMESPACE_PAGE_ROWS: u32 = 512;
pub const MAX_NAMESPACE_PAGE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NamespaceSnapshotPage {
    pub entries: Vec<FileEntry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
    pub page_sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eof_witness: Option<String>,
    pub snapshot_id: String,
    pub query_sha256: String,
    pub first_ordinal: u64,
}

pub struct FileNamespaceSnapshot {
    scope: SourceReadScope,
    native: ReadOnlySourceStorageHandle,
    snapshot: SourceReadSnapshot,
    manifest: SourceGenerationManifest,
    catalog_revision: u64,
    indexed: IndexedQuery,
    snapshot_id: String,
    query_sha256: String,
    page_rows: usize,
    page_bytes: u64,
    cursors: CursorBook,
    last_page: Option<checkpoint::PageReceipt>,
    _reservation: crate::resource_budget::ResourcePermit,
}

impl FileNamespaceSnapshot {
    /// Memory retained while a namespace snapshot and its page buffers are open.
    pub fn working_set_bytes(page_bytes: u64) -> Option<u64> {
        page_bytes.checked_mul(6)?.checked_add(64 * 1024)
    }

    pub fn open(
        case_root: &Path,
        source: SourceRevisionRef,
        query: NamespaceQuery,
        root_id: Option<&str>,
        page_bytes: u64,
    ) -> Result<Self, NamespaceSnapshotError> {
        Self::open_with_lifetime(case_root, source, query, root_id, page_bytes, None)
    }

    pub fn open_with_cursor_ttl(
        case_root: &Path,
        source: SourceRevisionRef,
        query: NamespaceQuery,
        root_id: Option<&str>,
        page_bytes: u64,
        cursor_ttl: Duration,
    ) -> Result<Self, NamespaceSnapshotError> {
        Self::open_with_lifetime(
            case_root,
            source,
            query,
            root_id,
            page_bytes,
            Some(cursor_ttl),
        )
    }

    fn open_with_lifetime(
        case_root: &Path,
        source: SourceRevisionRef,
        query: NamespaceQuery,
        root_id: Option<&str>,
        page_bytes: u64,
        cursor_ttl: Option<Duration>,
    ) -> Result<Self, NamespaceSnapshotError> {
        query::validate(&query, root_id, page_bytes)?;
        if cursor_ttl.is_some_and(|ttl| ttl.is_zero()) {
            return Err(NamespaceSnapshotError::InvalidQuery);
        }
        let SnapshotInputs {
            scope,
            native,
            snapshot,
            manifest,
            generation_name,
            catalog_revision,
            reservation,
        } = open_inputs(case_root, &source, page_bytes)?;
        let indexed = IndexedQuery::new(&native, &snapshot, &source.source_id, &query, root_id)?;
        let snapshot_id = canonical_identity(
            "file-namespace-snapshot-v1",
            &(
                &source,
                &generation_name,
                &manifest,
                scope.generation_identity(),
                catalog_revision,
            ),
        )?;
        let query_sha256 = domain::structure::canonical_identity_digest(
            "file-namespace-query-v1",
            &(&query, root_id, page_bytes),
        )?;
        let cursors = CursorBook::new(
            &source,
            &manifest,
            &snapshot_id,
            &query_sha256,
            &query.ordering,
            cursor_ttl,
            page_bytes,
        )?;
        let result = Self {
            scope,
            native,
            snapshot,
            manifest,
            catalog_revision,
            indexed,
            snapshot_id,
            query_sha256,
            page_rows: query.page_size as usize,
            page_bytes,
            cursors,
            last_page: None,
            _reservation: reservation,
        };
        result.validate()?;
        Ok(result)
    }

    pub fn snapshot_id(&self) -> &str {
        &self.snapshot_id
    }

    pub fn query_sha256(&self) -> &str {
        &self.query_sha256
    }

    pub fn validate_current(&self) -> Result<(), NamespaceSnapshotError> {
        self.validate()
    }

    pub fn generation_ref(
        &self,
    ) -> Result<domain::evidence_lineage::GenerationRef, NamespaceSnapshotError> {
        self.validate()?;
        self.scope
            .generation_ref()
            .map_err(NamespaceSnapshotError::Scope)
    }

    pub fn verified_catalog_identity(
        &self,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<serde_json::Value, NamespaceSnapshotError> {
        if !matches!(self.indexed, IndexedQuery::All) {
            return Err(NamespaceSnapshotError::InvalidQuery);
        }
        self.validate()?;
        let manifest = self
            .native
            .verified_catalog_manifest(&self.scope.source().source_id, cancel)?;
        if manifest != self.manifest {
            return Err(NamespaceSnapshotError::SourceInvalidated);
        }
        let value = serde_json::json!({
            "immutableDataDigest": manifest.immutable_data_digest,
            "projectionBatchDigest": manifest.projection_batch_digest,
            "catalogRevision": self.catalog_revision,
        });
        self.validate()?;
        Ok(value)
    }

    pub fn resume_from_checkpoint(
        case_root: &Path,
        source: SourceRevisionRef,
        query: NamespaceQuery,
        root_id: Option<&str>,
        page_bytes: u64,
        checkpoint: &NamespaceCheckpoint,
    ) -> Result<Self, NamespaceSnapshotError> {
        Self::open(case_root, source, query, root_id, page_bytes)?.with_checkpoint(checkpoint)
    }

    /// Resume on the already validated snapshot without taking a second page reservation.
    pub fn with_checkpoint(
        mut self,
        checkpoint: &NamespaceCheckpoint,
    ) -> Result<Self, NamespaceSnapshotError> {
        checkpoint::restore(&mut self, checkpoint)?;
        self.validate()?;
        Ok(self)
    }

    pub fn checkpoint(
        &self,
        writer: &(impl persistence_source::SourceWriteAccess + ?Sized),
        page: &NamespaceSnapshotPage,
    ) -> Result<NamespaceCheckpoint, NamespaceSnapshotError> {
        self.validate()?;
        let result = checkpoint::persist(self, writer, page)?;
        self.validate()?;
        Ok(result)
    }

    pub fn page(
        &mut self,
        cursor: Option<&str>,
    ) -> Result<NamespaceSnapshotPage, NamespaceSnapshotError> {
        self.validate()?;
        let state = self.cursors.resolve(cursor)?;
        let candidate = paging::collect(self, &state)?;
        self.validate()?;
        if let Some(next) = &candidate.next {
            self.cursors.issue(next.clone())?;
        }
        self.last_page = Some(checkpoint::PageReceipt::new(
            self,
            state,
            candidate.page.clone(),
            candidate.next,
        ));
        Ok(candidate.page)
    }

    pub fn entry_by_path(&self, path: &str) -> Result<Option<FileEntry>, NamespaceSnapshotError> {
        if path.is_empty() || path.contains('\0') {
            return Err(NamespaceSnapshotError::InvalidQuery);
        }
        self.validate()?;
        let page = self.native.catalog_find_by_path(
            &self.snapshot,
            &self.scope.source().source_id,
            path,
            None,
            persistence_source::store::ScanDirection::Forward,
            2,
        )?;
        if page.records.len() > 1 || page.next_cursor.is_some() {
            return Err(NamespaceSnapshotError::AmbiguousPath);
        }
        let entry = page
            .records
            .into_iter()
            .next()
            .map(persistence_source::repositories::file_entry);
        self.validate()?;
        Ok(entry)
    }

    pub fn parent_of(&self, entry_id: &str) -> Result<Option<FileEntry>, NamespaceSnapshotError> {
        self.validate()?;
        let source = &self.scope.source().source_id;
        let entry = self
            .native
            .catalog_get(&self.snapshot, source, entry_id)?
            .ok_or(NamespaceSnapshotError::MissingEntry)?;
        let parent = match entry.parent_id {
            Some(parent) => {
                let record = self
                    .native
                    .catalog_get(&self.snapshot, source, &parent)?
                    .ok_or(NamespaceSnapshotError::InvalidCatalog)?;
                let found = self
                    .entry_by_path(&record.path)?
                    .ok_or(NamespaceSnapshotError::InvalidCatalog)?;
                if found.id.0 != parent || !found.is_directory() {
                    return Err(NamespaceSnapshotError::InvalidCatalog);
                }
                Some(found)
            }
            None => None,
        };
        self.validate()?;
        Ok(parent)
    }

    fn validate(&self) -> Result<(), NamespaceSnapshotError> {
        self.scope.validate_cached().map_err(classify_scope_error)?;
        let current = self.native.snapshot();
        if self
            .native
            .generation_manifest(&self.scope.source().source_id)?
            != self.manifest
            || self.native.catalog_cursor_revision(&current)? != self.catalog_revision
        {
            return Err(NamespaceSnapshotError::SourceInvalidated);
        }
        self.cursors.validate_time()?;
        self.scope.validate_cached().map_err(classify_scope_error)
    }
}

fn classify_scope_error(error: std::io::Error) -> NamespaceSnapshotError {
    if error
        .get_ref()
        .is_some_and(|cause| cause.is::<super::SourceInvalidated>())
    {
        NamespaceSnapshotError::SourceInvalidated
    } else {
        NamespaceSnapshotError::Scope(error)
    }
}

struct SnapshotInputs {
    scope: SourceReadScope,
    native: ReadOnlySourceStorageHandle,
    snapshot: SourceReadSnapshot,
    manifest: SourceGenerationManifest,
    generation_name: String,
    catalog_revision: u64,
    reservation: crate::resource_budget::ResourcePermit,
}

fn open_inputs(
    case_root: &Path,
    source: &SourceRevisionRef,
    page_bytes: u64,
) -> Result<SnapshotInputs, NamespaceSnapshotError> {
    let case = persistence_sqlite::CaseReadSession::open(&case_root.join("app.db"))?;
    SourceRevisionRepo::new(&case).require_current(source)?;
    let storage = DataSourceRepo::new(&case)
        .find_storage(&domain::DataSourceId(source.source_id.clone()))?
        .ok_or(NamespaceSnapshotError::Unavailable)?;
    if !matches!(storage.import_state.as_str(), "ready" | "ready_metadata") {
        return Err(NamespaceSnapshotError::Unavailable);
    }
    let reservation = crate::resource_budget::global_pool().try_acquire(
        crate::resource_budget::Resources {
            bytes: FileNamespaceSnapshot::working_set_bytes(page_bytes)
                .ok_or(NamespaceSnapshotError::InvalidQuery)?,
            ..Default::default()
        },
        None,
    )?;
    let scope =
        SourceReadScope::acquire(case_root, source).map_err(NamespaceSnapshotError::Scope)?;
    let native = persistence_source::runtime::open_source_read_only(case_root, &source.source_id)?
        .catalog_handle(&source.source_id)?;
    let generation_name = native
        .source_root()
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(NamespaceSnapshotError::InvalidCatalog)?
        .to_owned();
    let manifest = native.generation_manifest(&source.source_id)?;
    let snapshot = native.snapshot();
    native.require_projection_complete(&snapshot, &source.source_id)?;
    let catalog_revision = native.catalog_cursor_revision(&snapshot)?;
    Ok(SnapshotInputs {
        scope,
        native,
        snapshot,
        manifest,
        generation_name,
        catalog_revision,
        reservation,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsupportedNamespaceFeature {
    NamePrefix,
    PathPrefix,
    EntryKind,
    CompoundFilter,
    NativePredicate,
    Ordering,
    Projection,
}

#[derive(Debug, thiserror::Error)]
pub enum NamespaceSnapshotError {
    #[error("namespace query is invalid")]
    InvalidQuery,
    #[error("namespace index does not support {0:?}")]
    Unsupported(UnsupportedNamespaceFeature),
    #[error("namespace source is unavailable")]
    Unavailable,
    #[error("namespace source changed or was retired")]
    SourceInvalidated,
    #[error("namespace entry is missing")]
    MissingEntry,
    #[error("namespace path identifies multiple entries")]
    AmbiguousPath,
    #[error("namespace catalog indexes are inconsistent")]
    InvalidCatalog,
    #[error("namespace cursor was not issued by this snapshot or was evicted")]
    UnknownCursor,
    #[error("namespace checkpoint does not match a persisted page receipt")]
    InvalidCheckpoint,
    #[error("namespace checkpoint belongs to a completed enumeration")]
    CompleteCheckpoint,
    #[error("namespace cursor has expired")]
    CursorExpired,
    #[error("namespace page row limit exceeded: requested {requested}, limit {limit}")]
    PageRows { requested: u32, limit: u32 },
    #[error("namespace page byte limit exceeded: required {required}, limit {limit}")]
    PageBytes { required: u64, limit: u64 },
    #[error("namespace arithmetic exceeded its supported range")]
    Overflow,
    #[error("namespace scope could not be acquired")]
    Scope(#[source] std::io::Error),
    #[error("namespace control access failed")]
    Database(#[from] persistence_sqlite::DbError),
    #[error("namespace storage access failed")]
    Storage(#[from] persistence_source::runtime::StorageRuntimeError),
    #[error("namespace identity is invalid")]
    Identity(#[from] domain::structure::CanonicalIdentityError),
    #[error("namespace serialization failed")]
    Serialization(#[from] serde_json::Error),
    #[error("namespace resources are unavailable")]
    Resource(#[from] crate::resource_budget::ResourceError),
    #[error("namespace checkpoint object access failed")]
    Artifact(#[from] artifact_storage::ArtifactStorageError),
    #[error("namespace checkpoint object metadata could not be read")]
    CheckpointIo(#[source] std::io::Error),
}
