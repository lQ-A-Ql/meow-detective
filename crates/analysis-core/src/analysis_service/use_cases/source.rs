use std::path::Path;

use domain::{CaseId, DataSourceId, DataSourceKind, DataSourcePlatform};
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use rusqlite::Connection;

use crate::analysis_service::AnalysisServiceError;
use source_kernel::source_db;

pub struct AnalysisSource {
    pub connection: Connection,
    pub platform: DataSourcePlatform,
}

pub(super) fn catalog_scope(
    case_conn: &Connection,
    case_root: &Path,
    case_id: &CaseId,
    source: &DataSourceId,
) -> Result<source_kernel::source_runtime::read_scope::SourceReadScope, AnalysisServiceError> {
    let reference =
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(case_conn)
            .current(&case_id.0, &source.0)?
            .0;
    Ok(
        evidence_access::source_runtime::content::acquire_catalog_scope(
            case_conn, case_root, &reference,
        )?,
    )
}

pub fn open_ready_analysis_source(
    case_conn: &Connection,
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
) -> Result<AnalysisSource, AnalysisServiceError> {
    let source_kind = DataSourceRepo::new(case_conn).source_kind(data_source_id)?;
    if source_kind == DataSourceKind::CephFs {
        return Err(AnalysisServiceError::Unsupported(
            "CephFS does not run host-platform artifact extraction".to_string(),
        ));
    }
    let source = source_db::open_ready_source_by_id(case_conn, case_root, case_id, data_source_id)?;
    Ok(AnalysisSource {
        connection: source.connection,
        platform: source.platform,
    })
}

pub(super) fn open_ready_analysis_source_read_only(
    case_conn: &Connection,
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
) -> Result<AnalysisSource, AnalysisServiceError> {
    if DataSourceRepo::new(case_conn).source_kind(data_source_id)? == DataSourceKind::CephFs {
        return Err(AnalysisServiceError::Unsupported(
            "CephFS does not run host-platform artifact extraction".to_string(),
        ));
    }
    let source = source_db::open_ready_source_read_only_by_id(
        case_conn,
        case_root,
        case_id,
        data_source_id,
    )?;
    Ok(AnalysisSource {
        connection: source.connection,
        platform: source.platform,
    })
}
