use std::path::Path;
use std::sync::atomic::AtomicBool;

use domain::analysis_query::{
    AndroidAnalysisRunDto, AndroidDeviceInfoDto, AndroidPackageSummaryDto,
};
use domain::evidence_lineage::ReceiptRef;
use domain::{CaseId, DataSourceId};
use persistence_sqlite::CaseReadAccess;

use super::result_read::AnalysisResultRead;
use super::runtime::AnalysisSourceReadRuntime;
use crate::analysis_service::android;
use crate::analysis_service::{validate_analysis_categories, AnalysisInput, AnalysisServiceError};
use evidence_access::file_service::{SourceReadContext, SourceReadSession};

pub fn run_bound_android_analysis(
    input: &mut AnalysisInput<'_>,
    runtime: &AnalysisSourceReadRuntime,
    cancel_token: &AtomicBool,
) -> Result<AndroidAnalysisRunDto, AnalysisServiceError> {
    super::super::cancellation::ensure_not_cancelled(cancel_token)?;
    input.validate()?;
    validate_analysis_categories(input.platform(), &["AndroidDevice", "AndroidPackages"])?;
    let _budget = input.admit_extraction(96, cancel_token)?;
    let mut session = SourceReadSession::open_bound(input.case_root(), input.scope().clone())
        .and_then(|session| session.configured(|context| Ok(runtime.bind(context))))
        .map_err(|error| AnalysisServiceError::Read(error.to_string()))?;
    let source_id = input.source_id().clone();
    let result = session
        .with_context(|reader| {
            Ok(input.with_source_fence(|source| {
                android::run_android_source_analysis(source, reader, &source_id, cancel_token)
            }))
        })
        .map_err(|error| AnalysisServiceError::Read(error.to_string()))??;
    super::super::cancellation::ensure_not_cancelled(cancel_token)?;
    input.validate()?;
    Ok(result)
}

pub fn get_source_android_device_info(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    receipt: &ReceiptRef,
) -> Result<AndroidDeviceInfoDto, AnalysisServiceError> {
    let source = AnalysisResultRead::open(
        case_conn,
        case_root,
        case_id,
        data_source_id,
        receipt,
        "AndroidDevice",
    )?;
    let mut summary =
        android::get_android_device_info(&source.handle, &source.snapshot, data_source_id)?;
    summary.result = Some(receipt.clone());
    Ok(summary)
}

#[allow(clippy::too_many_arguments)]
pub fn get_source_android_package_summary(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    receipt: &ReceiptRef,
    offset: u64,
    limit: u32,
    runtime: &AnalysisSourceReadRuntime,
) -> Result<AndroidPackageSummaryDto, AnalysisServiceError> {
    let source = AnalysisResultRead::open(
        case_conn,
        case_root,
        case_id,
        data_source_id,
        receipt,
        "AndroidPackages",
    )?;
    let mut reader = runtime.bind(
        SourceReadContext::new_bound(
            &source.connection,
            case_conn,
            case_root,
            source.catalog_scope(case_conn, case_root)?,
        )
        .map_err(|error| AnalysisServiceError::Read(error.to_string()))?,
    );
    let mut summary = android::get_android_package_summary(
        &source.handle,
        &source.snapshot,
        data_source_id,
        offset,
        limit,
    )?;
    android::hydrate_package_presentations(&source.connection, &mut reader, &mut summary)?;
    summary.result = Some(receipt.clone());
    Ok(summary)
}
