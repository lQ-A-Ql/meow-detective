use super::{catalog, phase::CatalogAttempt, publication::map_publication_error};
use domain::{CaseId, DataSource};
use evidence_access::storage_pools::open_mdraid_reader;
use evidence_access::storage_pools::MdRaidArrayPlan;
use evidence_access::storage_pools::MdRaidPlanError;
use persistence_source::publication::CatalogProjection;
use persistence_source::publication::StructureBuildRequest;
use persistence_source::publication::StructurePublicationValidator;
use std::{path::Path, sync::atomic::AtomicBool};

pub(super) struct CatalogBuild<'a> {
    pub case_conn: &'a mut persistence_sqlite::CaseWriteSession,
    pub case_root: &'a Path,
    pub case_id: &'a CaseId,
    pub source: &'a DataSource,
    pub plan: &'a MdRaidArrayPlan,
    pub fingerprint: &'a str,
    pub attempt: &'a CatalogAttempt,
    pub cancel: &'a AtomicBool,
    pub deadline_unix_ms: Option<u64>,
    pub validator: &'a dyn StructurePublicationValidator,
}

pub(super) fn build_and_publish(request: CatalogBuild<'_>) -> Result<(), MdRaidPlanError> {
    let mut publication = StructureBuildRequest {
        case_conn: request.case_conn,
        case_root: request.case_root,
        case_id: request.case_id,
        source: request.source,
        fingerprint: request.fingerprint,
        attempt: request.attempt,
        validator: request.validator,
        projection: CatalogProjection::Partition,
        cancel: request.cancel,
    };
    evidence_access::datasource_service::build_and_publish(
        &mut publication,
        map_publication_error,
        |connection| {
            catalog::enumerate_mdraid_catalog(
                request.source,
                connection,
                request.cancel,
                request.deadline_unix_ms,
            )?;
            drop(open_mdraid_reader(request.plan, request.cancel)?);
            Ok(())
        },
    )
}
