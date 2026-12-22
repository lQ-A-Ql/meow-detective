use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use domain::{structure::StructureViewAttempt, CaseId, DataSource, DataSourceId};
use persistence_fjall::{encode_key, KeyPart, KeyspaceName, PersistMode, VersionedEnvelope};
use persistence_sqlite::repositories::seal_for;
use persistence_sqlite::repositories::CatalogPublication;
use persistence_sqlite::repositories::CatalogPublicationRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::StructureViewAttemptRepo;

use persistence_sqlite::{CaseReadAccess, CaseReadView, CaseWriteSession, CaseWriteTx};

use crate::control::paths::{canonical_source_db_rel_path, source_db_path};
use crate::publication::build::{publish_source_build_db, verify_finalized_source_db};
use crate::session::SourceWriteAccess;

const STRUCTURE_VIEW_GENERATION: &str = "source.fjall";

mod recovery_files;
pub use recovery_files::restore_prepared_build;
mod lifecycle;
pub use lifecycle::{publish_build, recover_prepared_publication};
mod cleanup;
pub use cleanup::discard_unpublished_catalog_build;
mod registered;
pub use registered::verify_registered_catalog;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogProjection {
    SourceOnly,
    Partition,
}

#[derive(Debug, thiserror::Error)]
pub enum StructurePublicationError {
    #[error("structure publication database operation failed: {0}")]
    Database(#[from] persistence_sqlite::DbError),
    #[error("structure publication storage operation failed: {0}")]
    Storage(#[from] crate::runtime::StorageRuntimeError),
    #[error("structure publication generation operation failed: {0}")]
    Generation(#[from] persistence_fjall::FjallStorageError),
    #[error("structure publication I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("structure publication is inconsistent")]
    InvalidPublication,
    #[error("structure publication validation failed: {0}")]
    Validation(String),
    #[error("structure publication was cancelled")]
    Cancelled,
}

impl From<rusqlite::Error> for StructurePublicationError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(error.into())
    }
}

pub trait StructurePublicationAttempt {
    fn attempt_id(&self) -> &str;
    fn owner_id(&self) -> &str;
    fn refresh(
        &self,
        conn: &CaseWriteTx<'_>,
        source: &DataSourceId,
        fingerprint: &str,
    ) -> Result<(), StructurePublicationError>;
    fn finish_ready(
        &self,
        conn: &CaseWriteTx<'_>,
        source: &DataSourceId,
        fingerprint: &str,
    ) -> Result<(), StructurePublicationError>;
    fn finish_failed(
        &self,
        conn: &CaseWriteTx<'_>,
        source: &DataSourceId,
        fingerprint: &str,
        error: &str,
        cancelled: bool,
    ) -> Result<(), StructurePublicationError>;
}

pub trait StructurePublicationValidator {
    fn validate(
        &self,
        conn: CaseReadView<'_>,
        case_id: &CaseId,
        source: &DataSource,
        fingerprint: &str,
    ) -> Result<(), StructurePublicationError>;
}

pub struct StructureBuildRequest<'a> {
    pub case_conn: &'a mut CaseWriteSession,
    pub case_root: &'a Path,
    pub case_id: &'a CaseId,
    pub source: &'a DataSource,
    pub fingerprint: &'a str,
    pub attempt: &'a dyn StructurePublicationAttempt,
    pub validator: &'a dyn StructurePublicationValidator,
    pub projection: CatalogProjection,
    pub cancel: &'a AtomicBool,
}

#[derive(Clone, Copy)]
struct PublicationContext<'a> {
    case_root: &'a Path,
    case_id: &'a CaseId,
    source: &'a DataSource,
    fingerprint: &'a str,
    attempt: &'a dyn StructurePublicationAttempt,
    validator: &'a dyn StructurePublicationValidator,
    projection: CatalogProjection,
    cancel: &'a AtomicBool,
}

impl<'a> StructureBuildRequest<'a> {
    fn context(&self) -> PublicationContext<'a> {
        PublicationContext {
            case_root: self.case_root,
            case_id: self.case_id,
            source: self.source,
            fingerprint: self.fingerprint,
            attempt: self.attempt,
            validator: self.validator,
            projection: self.projection,
            cancel: self.cancel,
        }
    }
}

impl PublicationContext<'_> {
    fn fence(&self, conn: &CaseWriteTx<'_>) -> Result<(), StructurePublicationError> {
        ensure_not_cancelled(self.cancel)?;
        self.attempt
            .refresh(conn, &self.source.id, self.fingerprint)?;
        self.validator
            .validate(conn.read(), self.case_id, self.source, self.fingerprint)
    }
}

pub fn seal_catalog_generation(
    source_conn: &(impl SourceWriteAccess + ?Sized),
    source_id: &DataSourceId,
    attempt_id: &str,
    fingerprint: &str,
    projection: CatalogProjection,
    cancel: &AtomicBool,
) -> Result<String, StructurePublicationError> {
    seal_catalog_store(
        source_conn,
        source_id,
        attempt_id,
        fingerprint,
        projection,
        cancel,
        None,
    )
}

pub fn seal_catalog_generation_with_records(
    source_conn: &(impl SourceWriteAccess + ?Sized),
    source_id: &DataSourceId,
    attempt_id: &str,
    fingerprint: &str,
    projection: CatalogProjection,
    cancel: &AtomicBool,
    mut visit: impl FnMut(persistence_fjall::FileEntryRecord) -> persistence_fjall::Result<()>,
) -> Result<String, StructurePublicationError> {
    seal_catalog_store(
        source_conn,
        source_id,
        attempt_id,
        fingerprint,
        projection,
        cancel,
        Some(&mut visit),
    )
}

type VisitCatalogRecord<'a> =
    dyn FnMut(persistence_fjall::FileEntryRecord) -> persistence_fjall::Result<()> + 'a;

fn seal_catalog_store(
    source_conn: &(impl SourceWriteAccess + ?Sized),
    source_id: &DataSourceId,
    attempt_id: &str,
    fingerprint: &str,
    projection: CatalogProjection,
    cancel: &AtomicBool,
    visit: Option<&mut VisitCatalogRecord<'_>>,
) -> Result<String, StructurePublicationError> {
    ensure_not_cancelled(cancel)?;
    let store = crate::runtime::open_store_for_write_raw(crate::session::write_conn(source_conn))?
        .ok_or(StructurePublicationError::InvalidPublication)?;
    let expected = format!("source.fjall.build.{attempt_id}");
    if store
        .database()
        .path()
        .file_name()
        .and_then(|name| name.to_str())
        != Some(&expected)
    {
        return Err(StructurePublicationError::InvalidPublication);
    }
    if projection == CatalogProjection::Partition {
        let (keyspace, key, marker) = crate::runtime::partition_projection_marker(&source_id.0)?;
        store.write_envelope(keyspace, key, &marker, PersistMode::Buffer)?;
    }
    write_source_projection_complete(&store, &source_id.0)?;
    match visit {
        Some(visit) => persistence_fjall::seal_source_generation_with_catalog(
            &store,
            &source_id.0,
            attempt_id,
            fingerprint,
            cancel,
            visit,
        )?,
        None => persistence_fjall::seal_source_generation_with_control(
            &store,
            &source_id.0,
            attempt_id,
            fingerprint,
            cancel,
            |_, _| {},
        )?,
    };
    let manifest = persistence_fjall::pin_verified_immutable_catalog(&store, &source_id.0, cancel)?;
    Ok(manifest.immutable_data_digest)
}

pub fn seal_catalog(
    request: &StructureBuildRequest<'_>,
    source_conn: &(impl SourceWriteAccess + ?Sized),
) -> Result<String, StructurePublicationError> {
    seal_catalog_generation(
        source_conn,
        &request.source.id,
        request.attempt.attempt_id(),
        request.fingerprint,
        request.projection,
        request.cancel,
    )
}

pub fn verify_publication(
    conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    source: &DataSource,
    fingerprint: &str,
    case_id: &CaseId,
    projection: CatalogProjection,
    validator: &dyn StructurePublicationValidator,
) -> Result<(), StructurePublicationError> {
    let native = crate::runtime::open_source_read_only(case_root, &source.id.0)?;
    verify_open_publication(
        conn,
        &native,
        source,
        fingerprint,
        case_id,
        projection,
        validator,
    )
}

fn verify_open_publication(
    conn: &(impl CaseReadAccess + ?Sized),
    native: &crate::runtime::ReadOnlySourceStorageHandle,
    source: &DataSource,
    fingerprint: &str,
    case_id: &CaseId,
    projection: CatalogProjection,
    validator: &dyn StructurePublicationValidator,
) -> Result<(), StructurePublicationError> {
    validator.validate(conn.read(), case_id, source, fingerprint)?;
    let publications = CatalogPublicationRepo::new(conn);
    let stored = publications
        .find(&source.id)?
        .ok_or(StructurePublicationError::InvalidPublication)?;
    let manifest = native.generation_manifest(&source.id.0)?;
    let snapshot = native.snapshot();
    native.require_projection_complete(&snapshot, &source.id.0)?;
    let attempt = StructureViewAttemptRepo::new(conn)
        .find_for_attempt(&case_id.0, &source.id.0, &stored.attempt_id)?
        .ok_or(StructurePublicationError::InvalidPublication)?;
    if !native.source_projection_complete(&snapshot, &source.id.0)?
        || projection == CatalogProjection::Partition
            && !native.partition_projection_complete(&snapshot, &source.id.0)?
        || manifest.projection_batch_digest != fingerprint
        || attempt.attempt_id != stored.attempt_id
        || attempt.input_fingerprint != fingerprint
        || attempt.generation != STRUCTURE_VIEW_GENERATION
        || attempt.receipt != manifest.immutable_data_digest
        || !publications.is_published(
            &source.id,
            fingerprint,
            &canonical_source_db_rel_path(&source.id),
            &manifest.immutable_data_digest,
        )?
    {
        return Err(StructurePublicationError::InvalidPublication);
    }
    Ok(())
}

fn write_source_projection_complete(
    store: &persistence_fjall::SourceStore,
    source_id: &str,
) -> Result<(), StructurePublicationError> {
    let key = encode_key("projection", &[KeyPart::Text(source_id.to_owned())])?;
    let marker = VersionedEnvelope::new(
        "source_projection_complete",
        1,
        format!("projection:{source_id}"),
        source_id,
        1,
        source_id.as_bytes().to_vec(),
    );
    store.write_envelope(KeyspaceName::Meta, key, &marker, PersistMode::SyncAll)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn bind_view_attempt(
    conn: &CaseWriteTx<'_>,
    case_id: &CaseId,
    source_id: &str,
    input_fingerprint: &str,
    attempt_id: &str,
    owner_id: &str,
    receipt: &str,
) -> Result<(), StructurePublicationError> {
    StructureViewAttemptRepo::new(conn).bind(
        &case_id.0,
        &StructureViewAttempt {
            derived_source_id: source_id.into(),
            input_fingerprint: input_fingerprint.into(),
            attempt_id: attempt_id.into(),
            owner_id: owner_id.into(),
            generation: STRUCTURE_VIEW_GENERATION.into(),
            receipt: receipt.into(),
        },
    )?;
    Ok(())
}

pub fn ensure_not_cancelled(cancel: &AtomicBool) -> Result<(), StructurePublicationError> {
    if cancel.load(Ordering::Acquire) {
        Err(StructurePublicationError::Cancelled)
    } else {
        Ok(())
    }
}
