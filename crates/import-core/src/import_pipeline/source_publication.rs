use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use domain::{
    structure::{AcquisitionId, SourceRevisionContent, SourceRevisionRef},
    CaseId, DataSourceId, JobId,
};
use evidence_access::{
    source_runtime::SourceRuntime,
    structure_observation::{
        prepare_source_observations, ObservationPublication, PreparedSourceObservations,
        StructureObservationError,
    },
};
use persistence_sqlite::{
    repositories::{
        source_revision_repo::SourceRevisionRepo,
        storage_control_repo::{StorageControlRepo, StorageOperationState},
    },
    DbError,
};
use rusqlite::{Connection, Transaction, TransactionBehavior};
use transport::CommandError;

use super::context::ImportJobContext;

struct PreparedImportPublication {
    case_id: CaseId,
    source_id: DataSourceId,
    job_id: JobId,
    catalog_content: Option<SourceRevisionContent>,
    observations: Option<PreparedSourceObservations>,
    digest: String,
}

pub(super) fn publish_projection(
    ctx: &ImportJobContext<'_>,
    source: &domain::DataSource,
    logical_size: u64,
    digest: &str,
) -> Result<(), CommandError> {
    let started = Instant::now();
    super::runtime::validate_current(ctx.conn, ctx.runtime.as_deref())?;
    let prepared = PreparedImportPublication {
        case_id: ctx.case_id.clone(),
        source_id: source.id.clone(),
        job_id: ctx.job_id.clone(),
        catalog_content: prepare_catalog_content(ctx, source, logical_size, None)?,
        observations: prepare_observations(ctx, source, digest, None)?,
        digest: digest.into(),
    };
    tracing::info!(
        data_source_id = %source.id.0,
        elapsed_ms = super::profile::elapsed_ms(started.elapsed()),
        "Source import publication prepared"
    );
    prepared.commit(ctx.conn, ctx.runtime.as_deref(), ctx.options.cancel_token)
}

pub(crate) fn publish_catalog_projection(
    ctx: &ImportJobContext<'_>,
    source: &domain::DataSource,
    logical_size: u64,
    digest: &str,
    acquisition: &AcquisitionId,
    expected: Option<&SourceRevisionRef>,
    validate_observation: &dyn Fn(&Connection) -> Result<(), CommandError>,
) -> Result<(), CommandError> {
    let prepared = PreparedImportPublication {
        case_id: ctx.case_id.clone(),
        source_id: source.id.clone(),
        job_id: ctx.job_id.clone(),
        catalog_content: prepare_catalog_content(ctx, source, logical_size, Some(acquisition))?,
        observations: prepare_observations(ctx, source, digest, Some(acquisition))?,
        digest: digest.into(),
    };
    let state = match ctx.content_kind {
        super::context::ImportContentKind::Filesystem => "ready",
        super::context::ImportContentKind::CephBlueStoreMetadata => "ready_metadata",
    };
    prepared.commit_with_policy(
        ctx.conn,
        ctx.runtime.as_deref(),
        ctx.options.cancel_token,
        PublicationPolicy::Catalog {
            expected,
            state,
            validate_observation,
        },
    )
}

enum PublicationPolicy<'a> {
    Import,
    Catalog {
        expected: Option<&'a SourceRevisionRef>,
        state: &'static str,
        validate_observation: &'a dyn Fn(&Connection) -> Result<(), CommandError>,
    },
}

impl PreparedImportPublication {
    fn commit(
        self,
        connection: &Connection,
        runtime: Option<&SourceRuntime>,
        cancel: &AtomicBool,
    ) -> Result<(), CommandError> {
        self.commit_with_policy(connection, runtime, cancel, PublicationPolicy::Import)
    }

    fn commit_with_policy(
        self,
        connection: &Connection,
        runtime: Option<&SourceRuntime>,
        cancel: &AtomicBool,
        policy: PublicationPolicy<'_>,
    ) -> Result<(), CommandError> {
        ensure_not_cancelled(cancel)?;
        let lease = runtime.map(SourceRuntime::publication_lease);
        let _fence = lease
            .as_ref()
            .map(|lease| lease.fence_connection(connection));
        let admission_started = Instant::now();
        let transaction = Transaction::new_unchecked(connection, TransactionBehavior::Immediate)
            .map_err(|error| database_error("begin_import_publication", error.into()))?;
        let admission_ms = super::profile::elapsed_ms(admission_started.elapsed());
        let transaction_started = Instant::now();
        ensure_not_cancelled(cancel)?;
        super::runtime::validate_current(&transaction, runtime)?;
        if let PublicationPolicy::Catalog {
            expected: Some(reference),
            ..
        } = &policy
        {
            SourceRevisionRepo::new(&transaction)
                .require_current(reference)
                .map_err(|error| database_error("validate_catalog_revision", error))?;
        }
        if let Some(content) = &self.catalog_content {
            SourceRevisionRepo::new(&transaction)
                .bind(
                    &self.case_id.0,
                    &self.source_id.0,
                    content,
                    matches!(policy, PublicationPolicy::Import),
                )
                .map_err(|error| database_error("bind_catalog_revision", error))?;
        }
        if let Some(observations) = &self.observations {
            observations
                .publish_in_transaction(&transaction)
                .map_err(observation_error)?;
        }
        self.mark_committed(&transaction)?;
        if let PublicationPolicy::Catalog {
            state,
            validate_observation,
            ..
        } = policy
        {
            validate_observation(&transaction)?;
            persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(&transaction)
                .update_import_state(&self.source_id, state, None)
                .map_err(|error| database_error("publish_catalog_state", error))?;
            StorageControlRepo::new(&transaction)
                .update_operation_state(
                    &format!("source-import:{}", self.job_id.0),
                    StorageOperationState::Published,
                    &chrono::Utc::now().to_rfc3339(),
                    None,
                )
                .map_err(|error| database_error("publish_catalog_operation", error))?;
        }
        ensure_not_cancelled(cancel)?;
        transaction
            .commit()
            .map_err(|error| database_error("commit_import_publication", error.into()))?;
        tracing::info!(
            data_source_id = %self.source_id.0,
            admission_ms,
            transaction_ms = super::profile::elapsed_ms(transaction_started.elapsed()),
            "Source import publication committed"
        );
        Ok(())
    }

    fn mark_committed(&self, transaction: &Transaction<'_>) -> Result<(), CommandError> {
        let repo = StorageControlRepo::new(transaction);
        let operation_id = format!("source-import:{}", self.job_id.0);
        let changed = repo
            .update_expected_batch_digest(&operation_id, &self.digest)
            .map_err(|error| database_error("write_import_digest", error))?;
        if !changed {
            return Err(CommandError::internal("Source import operation is missing"));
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
    acquisition: Option<&AcquisitionId>,
) -> Result<Option<SourceRevisionContent>, CommandError> {
    if !matches!(
        source.kind,
        domain::DataSourceKind::LogicalDirectory | domain::DataSourceKind::LogicalArchive
    ) {
        return Ok(None);
    }
    let store = persistence_source::detail::require_source_store(ctx.source_connection()?)
        .map_err(|error| database_error("read_catalog_store", error))?;
    let manifest = persistence_source::fjall::read_source_generation_manifest(&store, &source.id.0)
        .map_err(|error| CommandError::internal(error.to_string()))?;
    let acquisition = acquisition.cloned().unwrap_or_else(|| {
        AcquisitionId(
            ctx.import_config
                .import_set
                .as_ref()
                .map(|set| set.import_set_id.clone())
                .unwrap_or_else(|| source.id.0.clone()),
        )
    });
    Ok(Some(SourceRevisionContent::observed(
        acquisition,
        logical_size,
        Some(format!("source-catalog:{}", manifest.immutable_data_digest)),
    )))
}

fn prepare_observations(
    ctx: &ImportJobContext<'_>,
    source: &domain::DataSource,
    digest: &str,
    acquisition: Option<&AcquisitionId>,
) -> Result<Option<PreparedSourceObservations>, CommandError> {
    let Some(plan) = ctx.import_config.collection_plan.as_ref() else {
        return Ok(None);
    };
    let observations = plan
        .native_observations(&source.source_path, &source.kind)
        .map_err(CommandError::from_typed_service_error)?;
    if observations.is_empty() {
        return Ok(None);
    }
    let identity = ctx
        .runtime
        .as_ref()
        .ok_or_else(|| CommandError::internal("Source runtime is missing"))?
        .identity();
    let reference = SourceRevisionRef {
        case_id: identity.case_id.clone(),
        source_id: identity.data_source_id.0.clone(),
        revision: identity.revision,
    };
    let source_connection = ctx.source_connection()?;
    let generation = persistence_source::detail::generation_name(source_connection)
        .map_err(|error| database_error("read_observation_generation", error))?;
    let acquisition_id = acquisition.map_or_else(
        || {
            ctx.import_config
                .import_set
                .as_ref()
                .map(|set| set.import_set_id.as_str())
                .unwrap_or(&source.id.0)
        },
        AcquisitionId::as_str,
    );
    prepare_source_observations(
        source_connection,
        &ObservationPublication {
            case_id: ctx.case_id,
            source: &reference,
            acquisition_id,
            attempt_id: &ctx.job_id.0,
            generation: &generation,
            receipt: digest,
        },
        observations,
    )
    .map(Some)
    .map_err(observation_error)
}

fn ensure_not_cancelled(cancel: &AtomicBool) -> Result<(), CommandError> {
    if cancel.load(Ordering::Acquire) {
        return Err(CommandError::cancelled(
            "Import cancelled before publication",
        ));
    }
    Ok(())
}

fn database_error(operation: &'static str, error: DbError) -> CommandError {
    let sqlite_extended_code = match &error {
        DbError::Sqlite(error) => error.sqlite_error().map(|error| error.extended_code),
        _ => None,
    };
    tracing::error!(operation, sqlite_extended_code, error = %error, "Import publication failed");
    source_kernel::connection::command_error_from_db(error)
}

fn observation_error(error: StructureObservationError) -> CommandError {
    match error {
        StructureObservationError::Database(error) => database_error("publish_observations", error),
        error => CommandError::from_service_error(error),
    }
}

#[cfg(test)]
#[path = "../../tests/unit/import_pipeline/source_publication.rs"]
mod tests;
