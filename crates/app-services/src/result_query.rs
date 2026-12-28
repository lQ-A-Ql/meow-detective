use domain::{
    evidence_lineage::{EvidenceRef, GenerationRef},
    query_page::{ResultOrigin, ResultPublication},
    structure::{canonical_identity, RevisionReadLease, SourceRevisionRef},
    CaseId, DataSourceId,
};
use persistence_sqlite::repositories::SourceCapabilityRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StructureReceiptRepo;
use persistence_sqlite::CaseReadAccess;
use persistence_sqlite::DbError;
use persistence_sqlite::DbResult;
use std::cell::Cell;

pub(crate) struct ResultReadIdentity {
    pub generation: GenerationRef,
    pub origin: ResultOrigin,
    leases: Vec<RevisionReadLease>,
    dependencies: Vec<SourceRevisionRef>,
    case_version: Cell<(i64, u64)>,
    collection: String,
    catalog_generation: GenerationRef,
    artifact_generation: GenerationRef,
    pin: Option<persistence_source::runtime::ReadOnlySourceStorageHandle>,
}

impl ResultReadIdentity {
    pub(crate) fn capture(
        case: &(impl CaseReadAccess + ?Sized),
        case_id: &CaseId,
        source_id: &DataSourceId,
        native: persistence_source::runtime::ReadOnlySourceStorageHandle,
        record_revision: u64,
        collection: &str,
    ) -> DbResult<Self> {
        let (revision, _) = SourceRevisionRepo::new(case).current(&case_id.0, &source_id.0)?;
        Self::from_source(case, revision, native, record_revision, collection)
    }

    pub(crate) fn capture_expected(
        case: &(impl CaseReadAccess + ?Sized),
        expected: &GenerationRef,
        native: persistence_source::runtime::ReadOnlySourceStorageHandle,
        record_revision: u64,
        collection: &str,
    ) -> DbResult<Self> {
        let identity = Self::from_source(
            case,
            expected.source_revision().clone(),
            native,
            record_revision,
            collection,
        )?;
        if identity.generation != *expected {
            return Err(DbError::SourceRevisionChanged);
        }
        Ok(identity)
    }

    pub(crate) fn from_source(
        case: &(impl CaseReadAccess + ?Sized),
        source: SourceRevisionRef,
        native: persistence_source::runtime::ReadOnlySourceStorageHandle,
        record_revision: u64,
        collection: &str,
    ) -> DbResult<Self> {
        let case_version = database_version(case)?;
        let dependencies = SourceRevisionRepo::new(case).dependency_revisions(&source)?;
        let leases = dependencies
            .iter()
            .map(|source| RevisionReadLease::acquire_generation(&source.case_id, &source.source_id))
            .collect();
        let storage_generation = generation_name(native.source_root())?;
        let snapshot = native.snapshot();
        let actual_revision = match collection {
            "artifacts" => native.artifact_cursor_revision(&snapshot),
            "timeline" => native.timeline_cursor_revision(&snapshot),
            _ => return Err(DbError::System("result collection is invalid".into())),
        }
        .map_err(|error| DbError::System(error.to_string()))?;
        if actual_revision != record_revision {
            return Err(DbError::SourceRevisionChanged);
        }
        let generation =
            result_generation(&source, &storage_generation, record_revision, collection)?;
        let catalog_generation =
            source_kernel::source_runtime::catalog_generation(&source, &native)?;
        let artifact_generation = result_generation(
            &source,
            &storage_generation,
            native
                .artifact_cursor_revision(&snapshot)
                .map_err(|error| DbError::System(error.to_string()))?,
            "artifacts",
        )?;
        let publication = publication_state(
            case,
            &generation,
            &storage_generation,
            record_revision,
            collection,
        )?;
        let identity = Self {
            generation,
            origin: ResultOrigin {
                storage_generation,
                record_revision,
                publication,
            },
            leases,
            dependencies,
            case_version: Cell::new(case_version),
            collection: collection.into(),
            catalog_generation,
            artifact_generation,
            pin: Some(native),
        };
        identity.require_current(case, &identity.origin.storage_generation, record_revision)?;
        Ok(identity)
    }

    /// A paged reader may release the generation between batches only when it
    /// rechecks both the revision and generation after reopening the source.
    pub(crate) fn into_reopenable(mut self) -> Self {
        self.pin = None;
        self
    }

    pub(crate) fn require_current(
        &self,
        case: &(impl CaseReadAccess + ?Sized),
        storage_generation: &str,
        record_revision: u64,
    ) -> DbResult<()> {
        if self.leases.iter().any(|lease| !lease.is_current())
            || storage_generation != self.origin.storage_generation
            || record_revision != self.origin.record_revision
        {
            return Err(DbError::SourceRevisionChanged);
        }
        let version = database_version(case)?;
        if version != self.case_version.get() {
            let dependencies = SourceRevisionRepo::new(case)
                .dependency_revisions(self.generation.source_revision())?;
            let publication = publication_state(
                case,
                &self.generation,
                &self.origin.storage_generation,
                self.origin.record_revision,
                &self.collection,
            )?;
            let after = database_version(case)?;
            if dependencies != self.dependencies
                || publication != self.origin.publication
                || after != version
            {
                return Err(DbError::SourceRevisionChanged);
            }
            self.case_version.set(version);
        }
        if self.leases.iter().any(|lease| !lease.is_current()) {
            return Err(DbError::SourceRevisionChanged);
        }
        Ok(())
    }

    pub(crate) fn file_reference(&self, local: &str) -> DbResult<EvidenceRef> {
        EvidenceRef::file(
            self.catalog_generation.clone(),
            domain::FileEntryId(local.into()),
        )
        .map_err(|error| DbError::System(error.to_string()))
    }

    pub(crate) fn source_reference(&self, local: &str) -> DbResult<Option<EvidenceRef>> {
        if local.is_empty() {
            return Ok(None);
        }
        if let Some(local) = local.strip_prefix("artifact:") {
            return EvidenceRef::artifact(
                self.artifact_generation.clone(),
                domain::ArtifactId(local.into()),
            )
            .map(Some)
            .map_err(|error| DbError::System(error.to_string()));
        }
        self.file_reference(local).map(Some)
    }
}

pub(crate) fn database_version(
    connection: &(impl CaseReadAccess + ?Sized),
) -> DbResult<(i64, u64)> {
    Ok((connection.data_version()?, connection.total_changes()))
}

fn result_generation(
    source: &SourceRevisionRef,
    storage_generation: &str,
    record_revision: u64,
    collection: &str,
) -> DbResult<GenerationRef> {
    GenerationRef::new(
        source.clone(),
        canonical_identity(
            "source-query-generation-v1",
            &(storage_generation, collection, record_revision),
        )
        .map_err(|error| DbError::System(error.to_string()))?,
    )
    .map_err(|error| DbError::System(error.to_string()))
}

fn publication_state(
    connection: &(impl CaseReadAccess + ?Sized),
    generation: &GenerationRef,
    storage_generation: &str,
    record_revision: u64,
    collection: &str,
) -> DbResult<ResultPublication> {
    let source = generation.source_revision();
    let Some(row) = SourceCapabilityRepo::new(connection).get(
        &source.case_id,
        &source.source_id,
        collection,
    )?
    else {
        return Ok(ResultPublication::Unconfirmed);
    };
    if row.derived != 0
        || row.result_generation_name.as_deref() != Some(storage_generation)
        || !matches!(row.state.as_str(), "ready" | "partial")
        || row
            .result_source_revision
            .and_then(|value| u64::try_from(value).ok())
            != Some(source.revision)
    {
        return Ok(ResultPublication::Unconfirmed);
    }
    let receipt_id = row
        .result_receipt_id
        .as_deref()
        .ok_or_else(|| DbError::System("published analysis receipt is missing".into()))?;
    let receipt = StructureReceiptRepo::new(connection)
        .confirmed_snapshot(&source.case_id, receipt_id)
        .map_err(|error| DbError::System(error.to_string()))?
        .ok_or(DbError::SourceRevisionChanged)?;
    if !row.matches_receipt(&receipt) || receipt.source_revision != *source {
        return Err(DbError::SourceRevisionChanged);
    }
    let confirmed_revision = SourceCapabilityRepo::new(connection)
        .published_record_revision(&row)?
        .ok_or(DbError::SourceRevisionChanged)?;
    if record_revision != confirmed_revision {
        return Ok(ResultPublication::Unconfirmed);
    }
    Ok(ResultPublication::Confirmed)
}

pub(crate) fn storage_generation(
    connection: &(impl persistence_source::SourceReadAccess + ?Sized),
) -> DbResult<String> {
    let handle = persistence_source::runtime::open_source_for_read(connection)?;
    generation_name(handle.source_root())
}

pub(crate) fn native_from_connection(
    connection: &(impl persistence_source::SourceReadAccess + ?Sized),
) -> DbResult<persistence_source::runtime::ReadOnlySourceStorageHandle> {
    persistence_source::runtime::open_source_for_read(connection)
}

pub(crate) fn generation_name(path: &std::path::Path) -> DbResult<String> {
    path.file_name()
        .and_then(|value| value.to_str())
        .map(str::to_owned)
        .ok_or_else(|| DbError::System("source result generation name is invalid".into()))
}

pub(crate) fn generation_digest<'a>(
    identities: impl Iterator<Item = &'a ResultReadIdentity>,
) -> DbResult<String> {
    let generations = identities
        .map(|identity| &identity.generation)
        .collect::<Vec<_>>();
    domain::structure::canonical_blake3("query-source-set-blake3-v1", &generations)
        .map_err(|error| DbError::System(error.to_string()))
}
