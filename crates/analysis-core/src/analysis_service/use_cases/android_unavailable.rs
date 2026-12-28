//! Keep callers of stored Android results on the typed service error path.
use std::{path::Path, sync::atomic::AtomicBool};

use domain::analysis_query::{
    AndroidAnalysisRunDto, AndroidDeviceInfoDto, AndroidPackageSummaryDto,
};
use domain::{evidence_lineage::ReceiptRef, CaseId, DataSourceId};
use persistence_sqlite::CaseReadAccess;

use super::AnalysisSourceReadRuntime;
use crate::analysis_service::{AnalysisInput, AnalysisServiceError};

pub fn run_bound_android_analysis(
    _: &mut AnalysisInput<'_>,
    _: &AnalysisSourceReadRuntime,
    _: &AtomicBool,
) -> Result<AndroidAnalysisRunDto, AnalysisServiceError> {
    Err(AnalysisServiceError::unsupported_platform("Android"))
}

pub fn get_source_android_device_info(
    _: &(impl CaseReadAccess + ?Sized),
    _: &Path,
    _: &CaseId,
    _: &DataSourceId,
    _: &ReceiptRef,
) -> Result<AndroidDeviceInfoDto, AnalysisServiceError> {
    Err(AnalysisServiceError::unsupported_platform("Android"))
}

#[allow(clippy::too_many_arguments)]
pub fn get_source_android_package_summary(
    _: &(impl CaseReadAccess + ?Sized),
    _: &Path,
    _: &CaseId,
    _: &DataSourceId,
    _: &ReceiptRef,
    _: u64,
    _: u32,
    _: &AnalysisSourceReadRuntime,
) -> Result<AndroidPackageSummaryDto, AnalysisServiceError> {
    Err(AnalysisServiceError::unsupported_platform("Android"))
}
