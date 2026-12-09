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
use persistence_source::runtime::ReadOnlySourceStorageHandle;
use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;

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
    connection: rusqlite::Connection,
    data_version: Option<u64>,
    verified_binding: String,
    current: ReadOnlySourceStorageHandle,
}

struct Database {
    connection: rusqlite::Connection,
    snapshot: snapshot::ScopeSnapshot,
    data_version: Option<u64>,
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
        let connection =
            persistence_sqlite::open_existing_case_read_only(&case_root.join("app.db"))
                .map_err(io::Error::other)?;
        let transaction = connection
            .unchecked_transaction()
            .map_err(io::Error::other)?;
        let dependencies = if published_generation.is_some() {
            fixed_dependencies.to_vec()
        } else {
            SourceRevisionRepo::new(&transaction)
                .dependency_revisions(source)
                .map_err(io::Error::other)?
        };
        let acquisition_id = SourceRevisionRepo::new(&transaction)
            .find_revision(source)
            .map_err(io::Error::other)?
            .ok_or_else(|| io::Error::other(SourceInvalidated))?
            .acquisition_id;
        let reservation = crate::resource_budget::global_pool()
            .acquire(
                crate::resource_budget::Resources {
                    bytes: 64 * 1024 + dependencies.len() as u64 * 4096,
                    ..Default::default()
                },
                None,
            )
            .map_err(crate::resource_budget::ResourceError::into_io)?;
        let leases = if published_generation.is_some() {
            vec![SourceReadLease::acquire_published(
                &source.case_id,
                &source.source_id,
            )]
        } else {
            dependencies
                .iter()
                .map(|reference| {
                    if physical_content {
                        SourceReadLease::acquire_physical(&reference.case_id, &reference.source_id)
                    } else {
                        SourceReadLease::acquire(&reference.case_id, &reference.source_id)
                    }
                })
                .collect()
        };
        let snapshot = if physical_content {
            snapshot::capture_physical(&transaction, source, &dependencies)?
        } else if published_generation.is_some() {
            snapshot::capture_published_generation(&transaction, source, &dependencies)?
        } else {
            snapshot::capture(&transaction, source, &dependencies)?
        };
        let fingerprint = snapshot::fingerprint(&snapshot)?;
        transaction.commit().map_err(io::Error::other)?;
        let (generation, manifest_identity) = if physical_content {
            (None, fingerprint.clone())
        } else if let Some((name, expected_identity)) = published_generation {
            (
                Some(open_published_generation(
                    &connection,
                    case_root,
                    source,
                    name,
                    expected_identity,
                )?),
                expected_identity.to_owned(),
            )
        } else {
            open_generation(&connection, case_root, source)?
        };
        let scope = Self(Arc::new(Scope {
            database: Mutex::new(Database {
                connection,
                snapshot,
                data_version: None,
            }),
            source: source.clone(),
            acquisition_id,
            fingerprint,
            dependencies,
            leases,
            generation,
            manifest_identity,
            physical: Vec::new(),
            physical_content,
            published_generation: published_generation.is_some(),
            _reservation: reservation,
        }));
        scope.validate_full()?;
        Ok(scope)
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
    pub fn fence_connection<'a>(
        &self,
        connection: &'a rusqlite::Connection,
    ) -> super::lease::SourcePublicationFence<'a> {
        super::lease::SourcePublicationFence::install_read_scope(connection, self.clone())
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
    conn: &rusqlite::Connection,
    root: &Path,
    source: &SourceRevisionRef,
) -> io::Result<(Option<Generation>, String)> {
    let source_id = domain::DataSourceId(source.source_id.clone());
    let storage = persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(conn)
        .find_storage(&source_id)
        .map_err(io::Error::other)?
        .ok_or_else(|| io::Error::other("source registration is missing"))?;
    if !matches!(storage.import_state.as_str(), "ready" | "ready_metadata") {
        return Ok((
            None,
            format!("physical-metadata-revision:{}", source.revision),
        ));
    }
    persistence_source::publication::catalog_publication::verify_registered_catalog(
        conn,
        root,
        &domain::CaseId(source.case_id.clone()),
        &source_id,
    )
    .map_err(io::Error::other)?;
    let control =
        persistence_source::control::open_registered_source_db_read_only(conn, root, &source_id)
            .map_err(io::Error::other)?;
    let binding = persistence_source::control::generation::generation_name(&control)
        .map_err(io::Error::other)?;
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
    conn: &rusqlite::Connection,
    root: &Path,
    source: &SourceRevisionRef,
    name: &str,
    expected_identity: &str,
) -> io::Result<Generation> {
    let source_id = domain::DataSourceId(source.source_id.clone());
    let storage = persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(conn)
        .find_storage(&source_id)
        .map_err(io::Error::other)?
        .ok_or_else(|| io::Error::other("source registration is missing"))?;
    if !matches!(storage.import_state.as_str(), "ready" | "ready_metadata") {
        return Err(io::Error::other(
            "published generation requires a ready source",
        ));
    }
    let control =
        persistence_source::control::open_registered_source_db_read_only(conn, root, &source_id)
            .map_err(io::Error::other)?;
    let database: String = control
        .query_row(
            "SELECT file FROM pragma_database_list WHERE name = 'main'",
            [],
            |row| row.get(0),
        )
        .map_err(io::Error::other)?;
    let directory = Path::new(&database)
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
