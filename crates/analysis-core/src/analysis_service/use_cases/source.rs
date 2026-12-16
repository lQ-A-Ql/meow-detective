use std::path::Path;

use domain::{CaseId, DataSourceId, DataSourceKind, DataSourcePlatform};
use persistence_source::{SourceReadAccess, SourceReadSession, SourceWriteSession};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::CaseReadAccess;

use crate::analysis_service::AnalysisServiceError;
use source_kernel::source_db;

pub struct AnalysisSource<S: SourceReadAccess = SourceWriteSession> {
    pub connection: S,
    pub platform: DataSourcePlatform,
}

pub fn open_ready_analysis_source(
    case_conn: &(impl CaseReadAccess + ?Sized),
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
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
) -> Result<AnalysisSource<SourceReadSession>, AnalysisServiceError> {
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
