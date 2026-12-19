use std::path::Path;

use domain::DataSource;
use persistence_sqlite::repositories::DataSourceRepo;

use super::{publication::RbdPublicationValidator, DerivedSourceResult, MaterializedRbdSource};
use crate::derived_source_service::catalog_manifest::load_current_source_summary;
use crate::derived_source_service::catalog_manifest::verify_current_source_manifest_deep;
use crate::derived_source_service::DerivedSourceError;
use crate::source_processing::catalog_phase_is_current;
use ceph_reconstruction::ceph_reconstruction::load_lineage_fingerprint;

pub(in crate::derived_source_service) fn ready_source_summary_if_current(
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    data_source: DataSource,
) -> DerivedSourceResult<Option<MaterializedRbdSource>> {
    let data_source_id = data_source.id.clone();
    let lineage_fingerprint = match load_lineage_fingerprint(case_conn, &data_source_id) {
        Ok(fingerprint) => fingerprint,
        Err(error) => {
            tracing::warn!(
                data_source_id = %data_source_id.0,
                error = %error,
                "Ready RBD derived source has no valid lineage fingerprint"
            );
            return Ok(None);
        }
    };
    if !catalog_phase_is_current(case_conn, &data_source_id, &lineage_fingerprint)? {
        return Ok(None);
    }
    let source_connection = persistence_source::control::open_registered_source_db_read_only(
        case_conn,
        case_root,
        &data_source_id,
    )?;
    let Some(summary) = load_current_source_summary(
        &source_connection,
        &lineage_fingerprint,
        data_source.clone(),
    )?
    else {
        return Ok(None);
    };
    let case_id = DataSourceRepo::new(case_conn).case_id(&data_source_id)?;
    let validator = RbdPublicationValidator {
        case_root,
        publication_guard: None,
    };
    if let Err(error) = persistence_source::publication::verify_publication(
        case_conn,
        case_root,
        &data_source,
        &crate::derived_source_service::catalog_manifest::catalog_fingerprint_for_source(
            &lineage_fingerprint,
        ),
        &case_id,
        persistence_source::publication::CatalogProjection::Partition,
        &validator,
    ) {
        tracing::warn!(
            data_source_id = %data_source_id.0,
            error = %error,
            "Published RBD Catalog has no matching publication receipt"
        );
        return Ok(None);
    }
    Ok(Some(summary))
}

pub fn verify_derived_source_catalog(
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &domain::CaseId,
    data_source_id: &domain::DataSourceId,
) -> DerivedSourceResult<bool> {
    let source = DataSourceRepo::new(case_conn)
        .find_by_case(case_id)?
        .into_iter()
        .find(|source| {
            source.id == *data_source_id && source.kind == domain::DataSourceKind::CephRbd
        })
        .ok_or_else(|| {
            DerivedSourceError::InconsistentState(format!(
                "derived source {} does not belong to case {}",
                data_source_id.0, case_id.0
            ))
        })?;
    let lineage_fingerprint = load_lineage_fingerprint(case_conn, data_source_id)
        .map_err(|error| DerivedSourceError::Reconstruction(error.to_string()))?;
    let connection = persistence_source::control::open_registered_source_db_read_only(
        case_conn,
        case_root,
        data_source_id,
    )?;
    verify_current_source_manifest_deep(&connection, &lineage_fingerprint, source)
}
