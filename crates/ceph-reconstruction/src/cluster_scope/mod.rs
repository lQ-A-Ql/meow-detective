//! Ceph scope coverage report artifacts.

mod ceph_scope_report;
mod scope_storage;

pub use ceph_scope_report::{
    read_ceph_scope_coverage_report, write_ceph_scope_coverage_report, CephScopeReportError,
    Result as CephScopeReportResult,
};
pub(crate) use scope_storage::artifact_path;
