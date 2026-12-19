use persistence_sqlite::CaseReadAccess;
use std::{path::Path, sync::atomic::AtomicBool};

use domain::{CaseId, DataSource, DataSourceId};
use persistence_sqlite::repositories::CephRbdReplicaRecord;
use persistence_sqlite::repositories::DataSourceRepo;

use super::{
    catalog_build::{build_and_enumerate_source, CatalogBuildRequest},
    derived_data_source_id, DerivedSourceError, DerivedSourceResult, MaterializedRbdSource,
};
use crate::derived_source_service::finalizer::begin_catalog_phase;
use crate::derived_source_service::finalizer::defer_catalog_phase;
use crate::derived_source_service::finalizer::fail_catalog_phase;
use crate::derived_source_service::finalizer::start_catalog_heartbeat;
use crate::source_processing::PhaseClaim;
use crate::source_processing::ProcessingPhaseAttempt;
use ceph_reconstruction::ceph_reconstruction::{
    RadosReplicaSource, RbdImageDescriptor, RbdReplicaPolicy,
};

mod current;
mod guards;
mod publication;
mod recovery;
pub(super) mod registration;
pub(super) use current::ready_source_summary_if_current;
pub use current::verify_derived_source_catalog;
use guards::ensure_not_cancelled;
use publication::{publication_request, RbdPublicationAttempt, RbdPublicationValidator};
use recovery::reuse_existing_catalog;
use registration::{build_data_source, register_derived_source, validate_existing_registration};

pub(super) struct RbdMaterializationContext<'a> {
    pub(super) case_conn: &'a mut persistence_sqlite::CaseWriteSession,
    pub(super) case_root: &'a Path,
    pub(super) case_id: &'a CaseId,
    pub(super) ceph_scope_id: &'a str,
    pub(super) replicas: &'a [RadosReplicaSource],
    pub(super) replica_records: &'a [CephRbdReplicaRecord],
    pub(super) policy: &'a RbdReplicaPolicy,
    pub(super) cancel_token: &'a AtomicBool,
    pub(super) deadline_unix_ms: Option<u64>,
    pub(super) publication_guard: Option<&'a crate::cluster_service::PublicationGuard<'a>>,
}

enum PreparedDerivedSource {
    Ready(MaterializedRbdSource),
    Pending {
        data_source: DataSource,
        fingerprint: String,
    },
}

pub(super) fn materialize_one_rbd_source(
    mut context: RbdMaterializationContext<'_>,
    descriptor: RbdImageDescriptor,
) -> DerivedSourceResult<MaterializedRbdSource> {
    ensure_not_cancelled(context.cancel_token)?;
    if let Some(guard) = context.publication_guard {
        guard(context.case_conn.read())?;
    }
    let data_source_id = derived_data_source_id(context.ceph_scope_id, &descriptor.metadata.id)?;
    match prepare_derived_source(&mut context, &data_source_id, &descriptor)? {
        PreparedDerivedSource::Ready(ready) => Ok(ready),
        PreparedDerivedSource::Pending {
            data_source,
            fingerprint,
        } => run_catalog_materialization(
            context,
            descriptor,
            data_source_id,
            data_source,
            fingerprint,
        ),
    }
}

fn prepare_derived_source(
    context: &mut RbdMaterializationContext<'_>,
    data_source_id: &DataSourceId,
    descriptor: &RbdImageDescriptor,
) -> DerivedSourceResult<PreparedDerivedSource> {
    let desired_source = build_data_source(context.ceph_scope_id, data_source_id, descriptor);
    let existing_source = DataSourceRepo::new(context.case_conn)
        .find_by_case(context.case_id)?
        .into_iter()
        .find(|source| source.id == *data_source_id);
    let (data_source, fingerprint) = match existing_source {
        Some(existing_source) => {
            let fingerprint = validate_existing_registration(
                context.case_conn,
                context.ceph_scope_id,
                &existing_source,
                &desired_source,
                descriptor,
                context.replica_records,
                context.policy,
            )?;
            if let Some(ready) = reuse_existing_catalog(
                context.case_conn,
                context.case_root,
                context.case_id,
                data_source_id,
                context.publication_guard,
                context.cancel_token,
            )? {
                ensure_not_cancelled(context.cancel_token)?;
                return Ok(PreparedDerivedSource::Ready(ready));
            }
            (existing_source, fingerprint)
        }
        None => {
            ensure_not_cancelled(context.cancel_token)?;
            let fingerprint = register_derived_source(context, &desired_source, descriptor)?;
            (desired_source, fingerprint)
        }
    };
    Ok(PreparedDerivedSource::Pending {
        data_source,
        fingerprint,
    })
}

fn run_catalog_materialization(
    context: RbdMaterializationContext<'_>,
    descriptor: RbdImageDescriptor,
    data_source_id: DataSourceId,
    data_source: DataSource,
    fingerprint: String,
) -> DerivedSourceResult<MaterializedRbdSource> {
    let catalog_attempt = start_catalog(context.case_conn, &data_source_id, &fingerprint)?;
    let catalog_heartbeat = match start_catalog_heartbeat(
        context.case_conn,
        &data_source_id,
        &fingerprint,
        &catalog_attempt,
    ) {
        Ok(heartbeat) => heartbeat,
        Err(error) => {
            let error = DerivedSourceError::Database(error);
            record_catalog_failure(
                context.case_conn,
                &data_source_id,
                &fingerprint,
                &catalog_attempt,
                &error,
            );
            return Err(error);
        }
    };
    let catalog_result = build_and_enumerate_source(CatalogBuildRequest {
        case_conn: context.case_conn.read(),
        case_root: context.case_root,
        case_id: context.case_id,
        data_source: &data_source,
        replicas: context.replicas,
        policy: context.policy,
        descriptor: &descriptor,
        lineage_fingerprint: &fingerprint,
        catalog_attempt: &catalog_attempt,
        cancel_token: context.cancel_token,
        deadline_unix_ms: context.deadline_unix_ms,
    });
    let lease_lost = catalog_heartbeat.lease_lost();
    drop(catalog_heartbeat);
    if lease_lost && catalog_result.is_ok() {
        let error = DerivedSourceError::ProcessingBusy { phase: "catalog" };
        record_catalog_failure(
            context.case_conn,
            &data_source_id,
            &fingerprint,
            &catalog_attempt,
            &error,
        );
        return Err(error);
    }
    handle_catalog_result(
        context.case_conn,
        context.case_root,
        context.case_id,
        data_source,
        &data_source_id,
        &fingerprint,
        &catalog_attempt,
        context.cancel_token,
        context.publication_guard,
        catalog_result,
    )
}

#[allow(clippy::too_many_arguments)]
fn handle_catalog_result(
    case_conn: &mut persistence_sqlite::CaseWriteSession,
    case_root: &Path,
    case_id: &CaseId,
    data_source: DataSource,
    data_source_id: &DataSourceId,
    fingerprint: &str,
    catalog_attempt: &ProcessingPhaseAttempt,
    cancel_token: &AtomicBool,
    publication_guard: Option<&crate::cluster_service::PublicationGuard<'_>>,
    catalog_result: DerivedSourceResult<(MaterializedRbdSource, String)>,
) -> DerivedSourceResult<MaterializedRbdSource> {
    match catalog_result {
        Ok((summary, publication_digest)) => match finish_materialization(
            case_conn,
            case_root,
            case_id,
            data_source,
            summary,
            &publication_digest,
            fingerprint,
            catalog_attempt,
            cancel_token,
            publication_guard,
        ) {
            Ok(materialized) => Ok(materialized),
            Err(DerivedSourceError::ProcessingCancelled) => {
                record_catalog_deferred(case_conn, data_source_id, fingerprint, catalog_attempt);
                Err(DerivedSourceError::ProcessingCancelled)
            }
            Err(error) => {
                record_catalog_failure(
                    case_conn,
                    data_source_id,
                    fingerprint,
                    catalog_attempt,
                    &error,
                );
                Err(error)
            }
        },
        Err(DerivedSourceError::ProcessingCancelled) => {
            record_catalog_deferred(case_conn, data_source_id, fingerprint, catalog_attempt);
            Err(DerivedSourceError::ProcessingCancelled)
        }
        Err(error) => {
            record_catalog_failure(
                case_conn,
                data_source_id,
                fingerprint,
                catalog_attempt,
                &error,
            );
            Err(error)
        }
    }
}

fn start_catalog(
    case_conn: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
    data_source_id: &DataSourceId,
    fingerprint: &str,
) -> DerivedSourceResult<ProcessingPhaseAttempt> {
    match begin_catalog_phase(case_conn, data_source_id, fingerprint) {
        Ok(PhaseClaim::Acquired(attempt)) => Ok(attempt),
        Ok(PhaseClaim::Ready(_)) => Err(DerivedSourceError::InconsistentState(
            "catalog phase is ready while the derived source is not ready".to_string(),
        )),
        Ok(PhaseClaim::Busy(_)) => Err(DerivedSourceError::ProcessingBusy { phase: "catalog" }),
        Err(error) => Err(DerivedSourceError::Database(error)),
    }
}

#[allow(clippy::too_many_arguments)]
fn finish_materialization(
    case_conn: &mut persistence_sqlite::CaseWriteSession,
    case_root: &Path,
    case_id: &CaseId,
    data_source: DataSource,
    summary: MaterializedRbdSource,
    publication_digest: &str,
    fingerprint: &str,
    catalog_attempt: &ProcessingPhaseAttempt,
    cancel_token: &AtomicBool,
    publication_guard: Option<&crate::cluster_service::PublicationGuard<'_>>,
) -> DerivedSourceResult<MaterializedRbdSource> {
    ensure_not_cancelled(cancel_token)?;
    let validator = RbdPublicationValidator {
        case_root,
        publication_guard,
    };
    let attempt = RbdPublicationAttempt {
        attempt: catalog_attempt,
        summary: &summary,
        lineage_fingerprint: fingerprint,
    };
    let catalog_fingerprint =
        crate::derived_source_service::catalog_manifest::catalog_fingerprint_for_source(
            fingerprint,
        );
    let mut request = publication_request(
        case_conn,
        case_root,
        case_id,
        &data_source,
        &catalog_fingerprint,
        &attempt,
        &validator,
        cancel_token,
    );
    persistence_source::publication::publish_build(&mut request, publication_digest)?;
    Ok(MaterializedRbdSource {
        data_source,
        ..summary
    })
}

fn record_catalog_deferred(
    case_conn: &mut persistence_sqlite::CaseWriteSession,
    data_source_id: &DataSourceId,
    fingerprint: &str,
    attempt: &ProcessingPhaseAttempt,
) {
    const REASON: &str = "RBD Catalog materialization cancelled; retry is safe";
    if let Err(state_error) =
        persist_catalog_deferred(case_conn, data_source_id, fingerprint, attempt, REASON)
    {
        tracing::warn!(
            data_source_id = %data_source_id.0,
            error = %state_error,
            "Failed to persist the deferred RBD derived-source state"
        );
    }
}

fn persist_catalog_deferred(
    case_conn: &mut persistence_sqlite::CaseWriteSession,
    data_source_id: &DataSourceId,
    fingerprint: &str,
    attempt: &ProcessingPhaseAttempt,
    reason: &str,
) -> DerivedSourceResult<()> {
    case_conn.with_immediate_tx(|transaction| {
        defer_catalog_phase(transaction, data_source_id, fingerprint, attempt, reason)?;
        DataSourceRepo::new(transaction).update_import_state(
            data_source_id,
            "pending",
            Some(reason),
        )?;

        Ok::<_, DerivedSourceError>(())
    })?;
    Ok(())
}

fn record_catalog_failure(
    case_conn: &mut persistence_sqlite::CaseWriteSession,
    data_source_id: &DataSourceId,
    fingerprint: &str,
    attempt: &ProcessingPhaseAttempt,
    error: &DerivedSourceError,
) {
    if let Err(state_error) =
        persist_catalog_failure(case_conn, data_source_id, fingerprint, attempt, error)
    {
        tracing::warn!(
            data_source_id = %data_source_id.0,
            error = %state_error,
            "Failed to persist the failed RBD derived-source state"
        );
    }
}

fn persist_catalog_failure(
    case_conn: &mut persistence_sqlite::CaseWriteSession,
    data_source_id: &DataSourceId,
    fingerprint: &str,
    attempt: &ProcessingPhaseAttempt,
    error: &DerivedSourceError,
) -> DerivedSourceResult<()> {
    case_conn.with_immediate_tx(|transaction| {
        fail_catalog_phase(
            transaction,
            data_source_id,
            fingerprint,
            attempt,
            &error.to_string(),
        )?;
        DataSourceRepo::new(transaction).update_import_state(
            data_source_id,
            "failed",
            Some(&error.to_string()),
        )?;

        Ok::<_, DerivedSourceError>(())
    })?;
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/derived_source_service/materialization.rs"]
mod tests;
