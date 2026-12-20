//! Bind disposable import work to the physical member metadata seen by its owner.
use evidence_core::EvidenceReaderFactory;
use persistence_source::repositories::FileRepo;
use persistence_source::repositories::SourceMetaRepo;
use persistence_source::SourceWriteAccess;

const SOURCE_VIEW_KEY: &str = "import:physical-member-metadata:v1";
const COLLECTION_VIEW_KEY: &str = "import:collection-logical-content:v1";

#[derive(Debug, thiserror::Error)]
pub(crate) enum ResumeIdentityError {
    #[error("Source members changed since import planning; re-import the evidence")]
    Changed,
    #[error("Existing import work has no verifiable source view; re-import the evidence")]
    Unbound,
    #[error("Live-device import work has no stable snapshot and cannot be resumed")]
    LiveDevice,
    #[error(transparent)]
    Db(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl domain::error::ServiceErrorCategory for ResumeIdentityError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Db(error) => match error.category() {
                persistence_sqlite::DbErrorCategory::Cancelled => {
                    domain::error::ErrorCategory::Cancelled
                }
                persistence_sqlite::DbErrorCategory::Timeout => {
                    domain::error::ErrorCategory::Timeout
                }
                persistence_sqlite::DbErrorCategory::Io => domain::error::ErrorCategory::Io,
                persistence_sqlite::DbErrorCategory::Internal => {
                    domain::error::ErrorCategory::Internal
                }
            },
            Self::Io(_) => domain::error::ErrorCategory::Io,
            Self::LiveDevice => domain::error::ErrorCategory::Unsupported,
            Self::Changed | Self::Unbound => domain::error::ErrorCategory::Validation,
        }
    }
}

impl From<ResumeIdentityError> for crate::native_catalog_service::NativeCatalogError {
    fn from(error: ResumeIdentityError) -> Self {
        match error {
            ResumeIdentityError::Db(error) => Self::Database(error),
            ResumeIdentityError::Io(error) => Self::Io(error),
            ResumeIdentityError::LiveDevice => Self::ObservationRequired,
            ResumeIdentityError::Changed | ResumeIdentityError::Unbound => Self::SourceChanged,
        }
    }
}

pub(crate) fn bind_source_view(
    conn: &(impl SourceWriteAccess + ?Sized),
    source: &domain::DataSourceId,
    factory: &dyn EvidenceReaderFactory,
    case_root: &std::path::Path,
    initialize_view: bool,
) -> Result<(), ResumeIdentityError> {
    let repo = SourceMetaRepo::new(conn);
    let prior = repo.read(SOURCE_VIEW_KEY)?;
    if !initialize_view && prior.is_none() {
        return Err(ResumeIdentityError::Unbound);
    }
    // Existence matters even if an interrupted/corrupt manifest cannot deserialize.
    let staging_exists = crate::staging::staging_dir(case_root, &source.0).try_exists()?;
    if initialize_view && !staging_exists {
        persistence_source::runtime::open_store_for_write(conn)?;
    }
    let has_work = staging_exists
        || (prior.is_none() && FileRepo::new(conn).count_by_data_source(source)? > 1);
    match (factory.metadata_identity(), prior) {
        (Some(identity), Some(expected)) if identity == expected => Ok(()),
        (Some(_), Some(_)) => Err(ResumeIdentityError::Changed),
        (Some(_), None) if has_work => Err(ResumeIdentityError::Unbound),
        (Some(identity), None) => Ok(repo.write(SOURCE_VIEW_KEY, identity)?),
        (None, _) if has_work || !initialize_view => Err(ResumeIdentityError::LiveDevice),
        (None, None) => Ok(()),
        (None, Some(_)) => Err(ResumeIdentityError::Changed),
    }
}

pub(crate) fn require_existing_view(
    connection: &impl SourceWriteAccess,
    factory: &dyn EvidenceReaderFactory,
    collection: Option<&str>,
) -> Result<(), ResumeIdentityError> {
    let repo = SourceMetaRepo::new(connection);
    let prior = repo
        .read(SOURCE_VIEW_KEY)?
        .ok_or(ResumeIdentityError::Unbound)?;
    let identity = factory
        .metadata_identity()
        .ok_or(ResumeIdentityError::LiveDevice)?;
    if identity != prior || repo.read(COLLECTION_VIEW_KEY)?.as_deref() != collection {
        return Err(ResumeIdentityError::Changed);
    }
    factory.validate_snapshot()?;
    Ok(())
}

pub(crate) fn bind_collection_view(
    conn: &(impl SourceWriteAccess + ?Sized),
    fingerprint: Option<&str>,
    initialize_view: bool,
) -> Result<(), ResumeIdentityError> {
    let repo = SourceMetaRepo::new(conn);
    let prior = repo.read(COLLECTION_VIEW_KEY)?;
    match (fingerprint, prior) {
        (Some(identity), Some(expected)) if identity == expected => Ok(()),
        (Some(identity), None) if initialize_view => Ok(repo.write(COLLECTION_VIEW_KEY, identity)?),
        (None, None) => Ok(()),
        (Some(_), None) => Err(ResumeIdentityError::Unbound),
        _ => Err(ResumeIdentityError::Changed),
    }
}

#[cfg(test)]
#[path = "../tests/unit/source_resume_identity.rs"]
mod tests;
