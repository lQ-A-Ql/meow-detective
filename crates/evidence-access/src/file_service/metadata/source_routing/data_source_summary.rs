use std::path::Path;

use domain::source_query::{DataSourcePartition, DataSourceSummary, LinuxRootMount};
use domain::{CaseId, DataSource, DataSourceId};
use persistence_source::repositories::file_repo::FileRepo;
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use persistence_sqlite::CaseReadAccess;

use crate::file_service::{
    data_sources::{data_source_hash_status_label, data_source_provenance_status_label},
    FileServiceError,
};

use super::shared::{open_source_for_data_source, scoped_context};

#[derive(Default)]
struct SourceInventory {
    file_count: Option<u64>,
    partitions: Vec<DataSourcePartition>,
    gpt_disk_guid: Option<String>,
    linux_root_mounts: Vec<LinuxRootMount>,
    catalog_version: Option<String>,
    capture: Option<domain::structure::SourceCaptureRef>,
    catalog_generation: Option<String>,
}

/// Build sanitized summaries for every data source in a case.
pub fn get_data_sources_for_case(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
) -> Result<Vec<DataSourceSummary>, FileServiceError> {
    let sources = DataSourceRepo::new(case_conn).find_by_case(case_id)?;
    let mut summaries = Vec::with_capacity(sources.len());

    for source in sources {
        summaries.push(build_summary(case_conn, case_root, case_id, source)?);
    }
    enrich(case_conn, case_id, &mut summaries)?;
    Ok(summaries)
}

pub fn get_data_source_for_case(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    source_id: &DataSourceId,
) -> Result<DataSourceSummary, FileServiceError> {
    let source = DataSourceRepo::new(case_conn)
        .find_by_id(case_id, source_id)?
        .ok_or_else(|| FileServiceError::not_found("Data source not found"))?;
    let mut summary = build_summary(case_conn, case_root, case_id, source)?;
    enrich(case_conn, case_id, std::slice::from_mut(&mut summary))?;
    Ok(summary)
}

fn build_summary(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    source: DataSource,
) -> Result<DataSourceSummary, FileServiceError> {
    let storage = DataSourceRepo::new(case_conn)
        .find_storage(&source.id)?
        .ok_or_else(|| {
            FileServiceError::other(format!(
                "data source {} is missing storage metadata",
                source.id.0
            ))
        })?;
    let platform = crate::file_service::data_sources::required_data_source_platform(&storage)?;
    let original_disk_sha256 = crate::digest_service::current_logical_disk_sha256(
        case_conn,
        case_root,
        case_id,
        &source.id.0,
    )
    .map_err(|error| FileServiceError::other(error.to_string()))?;
    let inventory = if matches!(storage.import_state.as_str(), "ready" | "ready_metadata") {
        source_inventory(
            case_conn,
            case_root,
            case_id,
            &source,
            &platform,
            &storage.import_state,
        )?
    } else {
        SourceInventory::default()
    };

    Ok(DataSourceSummary {
        id: source.id.0.clone(),
        name: source.name,
        kind: source.kind.to_string(),
        source_path: source.source_path.display().to_string(),
        imported_at: source.imported_at.to_rfc3339(),
        file_count: inventory.file_count,
        storage_model: Some(storage.storage_model),
        source_db_rel_path: storage.source_db_rel_path,
        index_rel_path: storage.index_rel_path,
        staging_rel_path: storage.staging_rel_path,
        platform,
        profile: storage.profile,
        import_state: Some(storage.import_state),
        schema_version: storage.schema_version,
        last_error: storage.last_error,
        structure_run: None,
        catalog_version: inventory.catalog_version,
        source_hash: source.provenance.source_hash_sha256,
        hash_status: Some(data_source_hash_status_label(
            &source.provenance.hash_status,
        )),
        original_disk_hash_status: Some(
            if original_disk_sha256.is_some() {
                "ready"
            } else {
                "unknown"
            }
            .to_string(),
        ),
        original_disk_sha256,
        canonical_path: source
            .provenance
            .canonical_source_path
            .map(|path| path.display().to_string()),
        evidence_size: source.provenance.evidence_size,
        reader_kind: source.provenance.reader_kind,
        provenance_status: Some(data_source_provenance_status_label(
            &source.provenance.provenance_status,
        )),
        warnings: source.provenance.warnings,
        partitions: inventory.partitions,
        gpt_disk_guid: inventory.gpt_disk_guid,
        linux_root_mounts: inventory.linux_root_mounts,
        derivation: None,
        capture: inventory.capture,
        catalog_generation: inventory.catalog_generation,
    })
}

fn enrich(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_id: &CaseId,
    summaries: &mut [DataSourceSummary],
) -> Result<(), FileServiceError> {
    crate::file_service::source_run::enrich(case_conn, case_id, summaries)?;
    crate::file_service::data_source_derivation::enrich_data_source_derivations(
        case_conn, &case_id.0, summaries,
    )?;
    Ok(())
}

fn source_inventory(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    source: &domain::DataSource,
    platform: &str,
    import_state: &str,
) -> Result<SourceInventory, FileServiceError> {
    let source_conn = if import_state == "ready_metadata" {
        source_kernel::source_db::open_reconstruction_source_by_id(
            case_conn, case_root, case_id, &source.id,
        )?
        .connection
    } else {
        open_source_for_data_source(case_conn, case_root, case_id, &source.id)?
    };
    let revision =
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(case_conn)
            .current(&case_id.0, &source.id.0)?
            .0;
    let scope =
        crate::source_runtime::content::acquire_catalog_scope(case_conn, case_root, &revision)?;
    let capture = source_kernel::source_runtime::read_scope::binding_for_scope(&scope)
        .capture()
        .clone();
    let file_count = FileRepo::new(&source_conn)
        .count_by_data_source(&source.id)
        .map(Some)?;
    let records = crate::partition_query_service::PartitionQueryRepo::new(&source_conn)
        .find_by_data_source(&source.id.0)?;
    let (partitions, disk_guid) = crate::file_service::partition_identity::summaries(&records);
    let roots = if platform == "linux" {
        let mut context = scoped_context(&source_conn, case_conn, case_root, scope.clone())?;
        crate::file_service::linux_root_mounts::collect(
            &source_conn,
            &source.id,
            &partitions,
            &records,
            |id, length| crate::file_service::read_file_bytes_for_case(&mut context, id, 0, length),
        )?
    } else {
        Vec::new()
    };
    let store = persistence_source::runtime::require_source_store(&source_conn)?;
    let manifest = persistence_source::store::read_source_generation_manifest_at_path(
        store.path(),
        &source.id.0,
    )
    .map_err(|error| FileServiceError::other(error.to_string()))?;
    scope.validate_cached()?;
    Ok(SourceInventory {
        file_count,
        partitions,
        gpt_disk_guid: disk_guid,
        linux_root_mounts: roots,
        catalog_version: Some(manifest.immutable_data_digest),
        capture: Some(capture),
        catalog_generation: Some(scope.generation_identity().to_owned()),
    })
}
