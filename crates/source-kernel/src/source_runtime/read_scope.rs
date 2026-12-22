mod acquisition;
mod binding;
mod fork;
mod physical;
mod reader;
mod snapshot;
mod validation;

use std::{
    io,
    path::Path,
    sync::{Arc, Mutex},
};

use domain::structure::{canonical_identity_digest, AcquisitionId, SourceRevisionRef};
use persistence_source::{
    runtime::ReadOnlySourceStorageHandle, SourceReadAccess, SourceReadSession,
};
use persistence_sqlite::{CaseReadAccess, CaseReadSession};

use super::{lease::SourceReadLease, SourceInvalidated};

pub use binding::binding_for_scope;
pub use binding::{catalog_generation, require_generation, require_match, BindingError};
pub use reader::ScopedEvidenceReader;

/// Query native metadata without reading contents. Metadata equality is not
/// content verification across read windows; read scopes own the lock/epoch
/// needed on hosts without persistent native change stamps.
pub fn physical_file_identity(path: &Path) -> io::Result<Vec<u8>> {
    physical::file_identity(path)
}

/// Observe metadata and its native change identity through the same opened file.
/// Windows observations reject an active writer while collecting the tuple.
/// This is metadata change detection, not a digest of the file contents.
pub fn physical_file_observation(path: &Path) -> io::Result<(std::fs::Metadata, Vec<u8>)> {
    physical::file_observation(path)
}

#[cfg(windows)]
pub fn held_file_observation(file: &std::fs::File) -> io::Result<(std::fs::Metadata, Vec<u8>)> {
    physical::held_file_observation(file)
}

#[derive(Clone)]
pub struct SourceReadScope(Arc<Scope>);

struct Scope {
    database: Mutex<Database>,
    source: SourceRevisionRef,
    acquisition_id: AcquisitionId,
    fingerprint: String,
    dependencies: Vec<SourceRevisionRef>,
    leases: Vec<SourceReadLease>,
    generation: Option<Generation>,
    manifest_identity: String,
    physical: Vec<Arc<physical::PhysicalScope>>,
    physical_content: bool,
    published_generation: bool,
    _reservation: crate::resource_budget::ResourcePermit,
}

struct Generation {
    native: ReadOnlySourceStorageHandle,
    binding: String,
    root: std::path::PathBuf,
    control: Mutex<GenerationControl>,
}

struct GenerationControl {
    connection: SourceReadSession,
    data_version: Option<i64>,
    verified_binding: String,
    current: ReadOnlySourceStorageHandle,
}

struct Database {
    connection: CaseReadSession,
    snapshot: snapshot::ScopeSnapshot,
    data_version: Option<i64>,
}

impl SourceReadScope {
    pub fn acquire(case_root: &Path, source: &SourceRevisionRef) -> io::Result<Self> {
        Self::acquire_with_policy(case_root, source, &[], false, None)
    }

    pub fn acquire_physical(case_root: &Path, source: &SourceRevisionRef) -> io::Result<Self> {
        Self::acquire_with_policy(case_root, source, &[], true, None)
    }

    pub fn acquire_published_generation(
        case_root: &Path,
        source: &SourceRevisionRef,
        dependencies: &[SourceRevisionRef],
        generation: &str,
        generation_identity: &str,
    ) -> io::Result<Self> {
        if generation.trim().is_empty() || generation_identity.trim().is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "published generation identity is empty",
            ));
        }
        Self::acquire_with_policy(
            case_root,
            source,
            dependencies,
            false,
            Some((generation, generation_identity)),
        )
    }

    fn acquire_with_policy(
        case_root: &Path,
        source: &SourceRevisionRef,
        fixed_dependencies: &[SourceRevisionRef],
        physical_content: bool,
        published_generation: Option<(&str, &str)>,
    ) -> io::Result<Self> {
        acquisition::acquire(
            case_root,
            source,
            fixed_dependencies,
            physical_content,
            published_generation,
        )
    }

    pub fn with_backing_files(mut self, paths: &[std::path::PathBuf]) -> io::Result<Self> {
        let physical = physical::PhysicalScope::acquire(paths)?;
        let scope = Arc::get_mut(&mut self.0)
            .ok_or_else(|| io::Error::other("physical scope must be bound before sharing"))?;
        scope.fingerprint = canonical_identity_digest(
            "source-backed-read-scope-v1",
            &(&scope.fingerprint, physical.fingerprint()?),
        )
        .map_err(io::Error::other)?;
        scope.physical.push(Arc::new(physical));
        self.validate_full()?;
        Ok(self)
    }

    pub fn source(&self) -> &SourceRevisionRef {
        &self.0.source
    }
    pub(crate) fn identity(&self) -> usize {
        Arc::as_ptr(&self.0) as usize
    }
    pub fn dependencies(&self) -> &[SourceRevisionRef] {
        &self.0.dependencies
    }
    pub fn fingerprint(&self) -> &str {
        &self.0.fingerprint
    }
    pub fn generation_identity(&self) -> &str {
        &self.0.manifest_identity
    }

    /// Immutable generation captured by this scope; physical-only scopes have none.
    pub fn generation_name(&self) -> Option<&str> {
        self.0
            .generation
            .as_ref()
            .map(|generation| generation.binding.as_str())
    }

    pub fn generation_ref(&self) -> io::Result<domain::evidence_lineage::GenerationRef> {
        self.validate_cached()?;
        domain::evidence_lineage::GenerationRef::new(
            self.source().clone(),
            self.generation_identity(),
        )
        .map_err(io::Error::other)
    }
    pub fn host_io_domain(&self) -> io::Result<super::leaf_schedule::HostIoDomainId> {
        self.validate_cached()?;
        let domain = super::identify_host_io_domain(
            self.0.physical.iter().flat_map(|physical| physical.files()),
        )?;
        self.validate_cached()?;
        Ok(domain)
    }
    pub fn with_case_fence<T, E>(
        &self,
        session: &mut persistence_sqlite::CaseWriteSession,
        operation: impl FnOnce(&mut persistence_sqlite::CaseWriteSession) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<persistence_sqlite::DbError> + From<io::Error>,
    {
        super::lease::SourcePublicationFence::with_case_guards(
            session,
            vec![self.clone().into()],
            operation,
        )
    }

    pub fn with_source_fence<T, E>(
        &self,
        session: &mut persistence_source::SourceWriteSession,
        operation: impl FnOnce(&mut persistence_source::SourceWriteSession) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<persistence_sqlite::DbError> + From<io::Error>,
    {
        super::lease::SourcePublicationFence::with_source_guards(
            session,
            vec![self.clone().into()],
            operation,
        )
    }

    pub fn wrap(
        &self,
        reader: Box<dyn evidence_core::EvidenceReader>,
    ) -> io::Result<Box<dyn evidence_core::EvidenceReader>> {
        self.validate_cached()?;
        Ok(Box::new(ScopedEvidenceReader::new(reader, self.clone())))
    }

    pub fn wrap_for_bounded_read(
        &self,
        reader: Box<dyn evidence_core::EvidenceReader>,
    ) -> io::Result<Box<dyn evidence_core::EvidenceReader>> {
        self.validate_cached()?;
        Ok(Box::new(ScopedEvidenceReader::for_bounded_read(
            reader,
            self.clone(),
        )))
    }
}

fn open_generation(
    conn: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    source: &SourceRevisionRef,
) -> io::Result<(Option<Generation>, String)> {
    let source_id = domain::DataSourceId(source.source_id.clone());
    let storage = persistence_sqlite::repositories::DataSourceRepo::new(conn)
        .find_storage(&source_id)
        .map_err(io::Error::other)?
        .ok_or_else(|| io::Error::other("source registration is missing"))?;
    if !matches!(storage.import_state.as_str(), "ready" | "ready_metadata") {
        return Ok((
            None,
            format!("physical-metadata-revision:{}", source.revision),
        ));
    }
    persistence_source::publication::verify_registered_catalog(
        conn,
        root,
        &domain::CaseId(source.case_id.clone()),
        &source_id,
    )
    .map_err(io::Error::other)?;
    let control =
        SourceReadSession::open_registered(conn, root, &source_id).map_err(io::Error::other)?;
    let binding = control.generation_name().map_err(io::Error::other)?;
    let native = persistence_source::runtime::open_source_read_only(root, &source.source_id)
        .map_err(io::Error::other)?;
    let identity = snapshot::manifest_identity(&native, &source.source_id)?;
    Ok((
        Some(Generation {
            native: native.clone(),
            binding: binding.clone(),
            root: root.into(),
            control: Mutex::new(GenerationControl {
                connection: control,
                data_version: None,
                verified_binding: binding,
                current: native,
            }),
        }),
        identity,
    ))
}

fn open_published_generation(
    conn: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    source: &SourceRevisionRef,
    name: &str,
    expected_identity: &str,
) -> io::Result<Generation> {
    let source_id = domain::DataSourceId(source.source_id.clone());
    let storage = persistence_sqlite::repositories::DataSourceRepo::new(conn)
        .find_storage(&source_id)
        .map_err(io::Error::other)?
        .ok_or_else(|| io::Error::other("source registration is missing"))?;
    if !matches!(storage.import_state.as_str(), "ready" | "ready_metadata") {
        return Err(io::Error::other(
            "published generation requires a ready source",
        ));
    }
    let control =
        SourceReadSession::open_registered(conn, root, &source_id).map_err(io::Error::other)?;
    let database = control
        .database_path()
        .ok_or_else(|| io::Error::other("source database has no path"))?;
    let directory = database
        .parent()
        .ok_or_else(|| io::Error::other("source database has no directory"))?;
    let path = persistence_source::control::safe_existing_case_path(root, &directory.join(name))
        .map_err(io::Error::other)?;
    let native = persistence_source::runtime::open_source_generation_read_only(
        root,
        &source.source_id,
        name,
    )
    .map_err(io::Error::other)?;
    let identity = snapshot::manifest_identity(&native, &source.source_id)?;
    if identity != expected_identity {
        return Err(io::Error::other(SourceInvalidated));
    }
    Ok(Generation {
        native: native.clone(),
        binding: name.to_owned(),
        root: path
            .parent()
            .ok_or_else(|| io::Error::other("published generation has no source directory"))?
            .to_path_buf(),
        control: Mutex::new(GenerationControl {
            connection: control,
            data_version: None,
            verified_binding: name.to_owned(),
            current: native,
        }),
    })
}
