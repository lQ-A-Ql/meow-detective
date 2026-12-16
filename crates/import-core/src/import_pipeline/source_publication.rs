use std::sync::atomic::AtomicBool;
use std::time::Instant;

use crate::native_catalog_service::NativeCatalogError as CatalogBuildError;
use domain::{
    structure::{AcquisitionId, SourceRevisionContent, SourceRevisionRef},
    CaseId, DataSourceId, JobId,
};
use evidence_access::source_runtime::SourceRuntime;
use evidence_access::structure_access::prepare_source_observations;
use evidence_access::structure_access::ObservationPublication;
use evidence_access::structure_access::PreparedSourceObservations;
use evidence_access::structure_access::StructureObservationError;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StorageControlRepo;
use persistence_sqlite::repositories::StorageOperationState;
use persistence_sqlite::repositories::StructureLifecycleRepo;
use persistence_sqlite::DbError;
use persistence_sqlite::{CaseWriteSession, CaseWriteTx};

use super::context::ImportJobContext;

struct PreparedImportPublication {
    case_id: CaseId,
    source_id: DataSourceId,
    job_id: JobId,
    catalog_content: Option<SourceRevisionContent>,
    observations: Option<PreparedSourceObservations>,
    digest: String,
}

pub(crate) fn publish_catalog_projection(
    ctx: &mut ImportJobContext<'_>,
    source: &domain::DataSource,
    expected: Option<&SourceRevisionRef>,
    handoff: &crate::native_catalog_service::CatalogHandoff,
    validate_observation: &dyn Fn(&CaseWriteTx<'_>) -> Result<(), CatalogBuildError>,
) -> Result<(), CatalogBuildError> {
    let acquisition = AcquisitionId(handoff.acquisition_id.clone());
    let handoff_json = serde_json::to_string(handoff).map_err(CatalogBuildError::ResultEncoding)?;
    let handoff_sha256 = infrastructure::hashing::sha256_bytes(handoff_json.as_bytes());
    let prepared = PreparedImportPublication {
        case_id: ctx.case_id.clone(),
        source_id: source.id.clone(),
        job_id: ctx.job_id.clone(),
        catalog_content: prepare_catalog_content(
            ctx,
            source,
            handoff.counts.total_bytes,
            &acquisition,
        )?,
        observations: prepare_observations(ctx, source, &handoff.batch_receipt, &acquisition)?,
        digest: handoff.batch_receipt.clone(),
    };
    let state = match ctx.content_kind {
        super::context::ImportContentKind::Filesystem => "ready",
        super::context::ImportContentKind::CephBlueStoreMetadata => "ready_metadata",
    };
    prepared.commit(
        ctx.conn,
        ctx.runtime.as_deref(),
        ctx.options.cancel_token,
        CatalogPublication {
            expected,
            state,
            deadline_unix_ms: ctx.options.deadline_unix_ms,
            validate_observation,
            handoff,
            handoff_json: &handoff_json,
            handoff_sha256: &handoff_sha256,
        },
    )
}

struct CatalogPublication<'a> {
    expected: Option<&'a SourceRevisionRef>,
    state: &'static str,
    deadline_unix_ms: Option<u64>,
    validate_observation: &'a dyn Fn(&CaseWriteTx<'_>) -> Result<(), CatalogBuildError>,
    handoff: &'a crate::native_catalog_service::CatalogHandoff,
    handoff_json: &'a str,
    handoff_sha256: &'a str,
}

impl PreparedImportPublication {
    fn commit(
        self,
        connection: &mut CaseWriteSession,
        runtime: Option<&SourceRuntime>,
        cancel: &AtomicBool,
        publication: CatalogPublication<'_>,
    ) -> Result<(), CatalogBuildError> {
        ensure_active(cancel, publication.deadline_unix_ms)?;
        let lease = runtime.map(SourceRuntime::publication_lease);
        let commit = |connection: &mut CaseWriteSession| {
            let admission_started = Instant::now();
            let mut admission_ms = 0;
            let mut transaction_started = admission_started;
            connection.with_immediate_tx(|transaction| {
                transaction_started = Instant::now();
                admission_ms = super::profile::elapsed_ms(admission_started.elapsed());
                ensure_active(cancel, publication.deadline_unix_ms)?;
                (publication.validate_observation)(&*transaction)?;
                super::runtime::validate_current(&*transaction, runtime)?;
                if let Some(reference) = publication.expected {
                    SourceRevisionRepo::new(&*transaction)
                        .require_current(reference)
                        .map_err(|error| database_error("validate_catalog_revision", error))?;
                }
                if let Some(content) = &self.catalog_content {
                    SourceRevisionRepo::new(&*transaction)
                        .bind(&self.case_id.0, &self.source_id.0, content, false)
                        .map_err(|error| database_error("bind_catalog_revision", error))?;
                }
                if let Some(observations) = &self.observations {
                    observations
                        .publish_in_transaction(&*transaction)
                        .map_err(observation_error)?;
                }
                self.mark_committed(&*transaction)?;
                StructureLifecycleRepo::new(&*transaction)
                    .upsert_source_catalog_handoff(
                        &publication.handoff.case_id,
                        &publication.handoff.source_id,
                        &publication.handoff.operation_id,
                        &publication.handoff.attempt_id,
                        publication.handoff_json,
                        publication.handoff_sha256,
                    )
                    .map_err(|error| database_error("prepare_catalog_handoff", error))?;
                persistence_sqlite::repositories::DataSourceRepo::new(&*transaction)
                    .update_import_state(&self.source_id, publication.state, None)
                    .map_err(|error| database_error("publish_catalog_state", error))?;
                StorageControlRepo::new(&*transaction)
                    .update_operation_state(
                        &super::source_import_operation_id(&self.source_id, &self.job_id),
                        StorageOperationState::Published,
                        &chrono::Utc::now().to_rfc3339(),
                        None,
                    )
                    .map_err(|error| database_error("publish_catalog_operation", error))?;
                ensure_active(cancel, publication.deadline_unix_ms)?;
                Ok::<_, CatalogBuildError>(())
            })?;
            tracing::info!(
                data_source_id = %self.source_id.0,
                admission_ms,
                transaction_ms = super::profile::elapsed_ms(transaction_started.elapsed()),
                "Source import publication committed"
            );
            Ok(())
        };
        match lease.as_ref() {
            Some(lease) => lease.with_case_fence(connection, commit),
            None => commit(connection),
        }
    }

    fn mark_committed(&self, transaction: &CaseWriteTx<'_>) -> Result<(), CatalogBuildError> {
        let repo = StorageControlRepo::new(transaction);
        let operation_id = super::source_import_operation_id(&self.source_id, &self.job_id);
        let changed = repo
            .update_expected_batch_digest(&operation_id, &self.digest)
            .map_err(|error| database_error("write_import_digest", error))?;
        if !changed {
            return Err(CatalogBuildError::SourceOperationMissing);
        }
        repo.update_operation_state(
            &operation_id,
            StorageOperationState::Committed,
            &chrono::Utc::now().to_rfc3339(),
            None,
        )
        .map_err(|error| database_error("mark_import_committed", error))?;
        Ok(())
    }
}

fn prepare_catalog_content(
    ctx: &ImportJobContext<'_>,
    source: &domain::DataSource,
    logical_size: u64,
    acquisition: &AcquisitionId,
) -> Result<Option<SourceRevisionContent>, CatalogBuildError> {
    if !matches!(
        source.kind,
        domain::DataSourceKind::LogicalDirectory | domain::DataSourceKind::LogicalArchive
    ) {
        return Ok(None);
    }
    let store = ctx
        .source_connection()?
        .require_store()
        .map_err(|error| database_error("read_catalog_store", error))?;
    let manifest =
        persistence_source::store::read_source_generation_manifest(&store, &source.id.0)?;
    Ok(Some(SourceRevisionContent::observed(
        acquisition.clone(),
        logical_size,
        Some(format!("source-catalog:{}", manifest.immutable_data_digest)),
    )))
}

fn prepare_observations(
    ctx: &ImportJobContext<'_>,
    source: &domain::DataSource,
    digest: &str,
    acquisition: &AcquisitionId,
) -> Result<Option<PreparedSourceObservations>, CatalogBuildError> {
    let Some(plan) = ctx.import_config.collection_plan.as_ref() else {
        return Ok(None);
    };
    let observations = plan.native_observations(&source.source_path, &source.kind)?;
    if observations.is_empty() {
        return Ok(None);
    }
    let identity = ctx
        .runtime
        .as_ref()
        .ok_or(CatalogBuildError::SourceRuntimeMissing)?
        .identity();
    let reference = SourceRevisionRef {
        case_id: identity.case_id.clone(),
        source_id: identity.data_source_id.0.clone(),
        revision: identity.revision,
    };
    let source_connection = ctx.source_connection()?;
    let generation = persistence_source::control::generation_name(source_connection)
        .map_err(|error| database_error("read_observation_generation", error))?;
    prepare_source_observations(
        source_connection,
        &ObservationPublication {
            case_id: ctx.case_id,
            source: &reference,
            acquisition_id: acquisition.as_str(),
            attempt_id: &ctx.job_id.0,
            generation: &generation,
            receipt: digest,
        },
        observations,
    )
    .map(Some)
    .map_err(observation_error)
}

fn ensure_active(
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> Result<(), CatalogBuildError> {
    Ok(evidence_core::reader::check_read_control(
        cancel,
        deadline_unix_ms,
    )?)
}

fn database_error(operation: &'static str, error: DbError) -> CatalogBuildError {
    tracing::error!(operation, error = %error, "Import publication failed");
    error.into()
}

fn observation_error(error: StructureObservationError) -> CatalogBuildError {
    match error {
        StructureObservationError::Database(error) => database_error("publish_observations", error),
        error => error.into(),
    }
}

#[cfg(test)]
#[path = "../../tests/unit/import_pipeline/source_publication.rs"]
mod tests;
