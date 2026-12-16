use persistence_sqlite::CaseReadAccess;
mod build;
mod registration;

use domain::{structure::SourceRevisionRef, CaseId, DataSource};
use evidence_access::storage_pools::BtrfsPoolPlan;
use evidence_access::storage_pools::BtrfsSourceError;
use persistence_source::publication;
use persistence_source::publication::CatalogPhaseAttempt;
use persistence_source::publication::CatalogProjection;
use persistence_source::publication::StructureBuildRequest;
use persistence_source::publication::StructurePublicationAttempt;
use persistence_source::publication::StructurePublicationError;
use persistence_source::publication::StructurePublicationValidator;
use persistence_sqlite::repositories::DataSourceProcessingPhaseRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::ProcessingPhase;
use persistence_sqlite::repositories::ProcessingPhaseClaim;
use persistence_sqlite::repositories::SourceRevisionRepo;
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const VERSION: u32 = 1;

pub fn materialize_btrfs_pool(
    conn: &mut persistence_sqlite::CaseWriteSession,
    root: &Path,
    case_id: &CaseId,
    plan: &BtrfsPoolPlan,
    inputs: &[SourceRevisionRef],
    cancel: &AtomicBool,
) -> Result<DataSource, BtrfsSourceError> {
    materialize_btrfs_pool_with_guard(conn, root, case_id, plan, inputs, cancel, None, None)
}

#[allow(clippy::too_many_arguments)]
pub fn materialize_btrfs_pool_with_guard(
    conn: &mut persistence_sqlite::CaseWriteSession,
    root: &Path,
    case_id: &CaseId,
    plan: &BtrfsPoolPlan,
    inputs: &[SourceRevisionRef],
    cancel: &AtomicBool,
    guard: Option<&super::PublicationGuard<'_>>,
    deadline_unix_ms: Option<u64>,
) -> Result<DataSource, BtrfsSourceError> {
    if cancel.load(Ordering::Acquire) {
        return Err(BtrfsSourceError::Cancelled);
    }
    if let Some(guard) = guard {
        guard(conn.read())?;
    }
    let source = registration::register(conn, root, case_id, plan, inputs)?;
    let fingerprint = plan.fingerprint()?;
    let validator = super::publication_guard::GuardedValidator {
        native: &Validator,
        guard,
    };
    let claim = DataSourceProcessingPhaseRepo::new(&conn).claim(
        &source.id,
        ProcessingPhase::Catalog,
        VERSION,
        &fingerprint,
        &uuid::Uuid::new_v4().to_string(),
    )?;
    let attempt = match claim {
        ProcessingPhaseClaim::Ready(_) => {
            publication::verify_publication(
                conn,
                root,
                &source,
                &fingerprint,
                case_id,
                CatalogProjection::SourceOnly,
                &validator,
            )?;
            return Ok(source);
        }
        ProcessingPhaseClaim::Busy(_) => return Err(BtrfsSourceError::Identity),
        ProcessingPhaseClaim::Acquired(record) => CatalogPhaseAttempt::new(record, VERSION)?,
    };
    let mut request = StructureBuildRequest {
        case_conn: conn,
        case_root: root,
        case_id,
        source: &source,
        fingerprint: &fingerprint,
        attempt: &attempt,
        validator: &validator,
        projection: CatalogProjection::SourceOnly,
        cancel,
    };
    if let Err(error) = build::execute(&mut request, plan, deadline_unix_ms) {
        let cancelled = cancel.load(Ordering::Acquire);
        conn.with_immediate_tx(|transaction| {
            attempt.finish_failed(
                transaction,
                &source.id,
                &fingerprint,
                &error.to_string(),
                cancelled,
            )?;
            DataSourceRepo::new(transaction).update_import_state(
                &source.id,
                if cancelled { "pending" } else { "failed" },
                Some(&error.to_string()),
            )?;

            Ok::<_, BtrfsSourceError>(())
        })?;
        return Err(error);
    }
    Ok(source)
}

struct Validator;
impl StructurePublicationValidator for Validator {
    fn validate(
        &self,
        conn: persistence_sqlite::CaseReadView<'_>,
        case_id: &CaseId,
        source: &DataSource,
        fingerprint: &str,
    ) -> Result<(), StructurePublicationError> {
        let plan = evidence_access::storage_pools::read_btrfs_pool_descriptor(&source.source_path)
            .map_err(|error| StructurePublicationError::Validation(error.to_string()))?;
        if plan
            .fingerprint()
            .map_err(|error| StructurePublicationError::Validation(error.to_string()))?
            != fingerprint
        {
            return Err(StructurePublicationError::InvalidPublication);
        }
        let (reference, _) = SourceRevisionRepo::new(&conn).current(&case_id.0, &source.id.0)?;
        evidence_access::storage_pools::validate_registered_btrfs_pool(&conn, &reference, &plan)
            .map_err(|error| StructurePublicationError::Validation(error.to_string()))
    }
}
