use domain::{CephScopeId, KubernetesScopeId};
use persistence_sqlite::repositories::LinuxTopologyScopeRepo;
use persistence_sqlite::repositories::LinuxTopologyScopeSummary;

use super::{ClusterServiceError, Result, TopologyScopeKind};

pub fn require_ceph_scope(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_id: &str,
    scope_id: &CephScopeId,
) -> Result<LinuxTopologyScopeSummary> {
    require_scope(connection, case_id, &scope_id.0, TopologyScopeKind::Ceph)
}

pub fn require_kubernetes_scope(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_id: &str,
    scope_id: &KubernetesScopeId,
) -> Result<LinuxTopologyScopeSummary> {
    require_scope(
        connection,
        case_id,
        &scope_id.0,
        TopologyScopeKind::Kubernetes,
    )
}

fn require_scope(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_id: &str,
    scope_id: &str,
    expected_kind: TopologyScopeKind,
) -> Result<LinuxTopologyScopeSummary> {
    let repo = LinuxTopologyScopeRepo::new(connection);
    let kind = repo
        .find_kind(scope_id)?
        .ok_or(ClusterServiceError::InvalidClusterId)?;
    if kind != expected_kind.as_str() {
        return Err(ClusterServiceError::Unsupported);
    }
    let summary = repo.find_summary(case_id, scope_id)?;
    summary.ok_or(ClusterServiceError::InvalidClusterId)
}
