use std::path::Path;

use super::*;

fn resolve(
    case_root: &Path,
    cluster_id: &str,
    pool_id: Option<i64>,
    replicas: usize,
) -> Result<ReplicaPolicyResolution, PoolEvidenceError> {
    LoadedClusterPolicyEvidence::load(case_root, cluster_id)?.resolve_policy(pool_id, replicas)
}

#[test]
fn missing_osdmap_evidence_rejects_rbd_policy_resolution() {
    let root = tempfile::TempDir::new().unwrap();
    let error = resolve(root.path(), "cluster-1", Some(8), 3).unwrap_err();
    assert!(matches!(error, PoolEvidenceError::PoolEvidenceUnavailable));
}

#[test]
fn invalid_osdmap_evidence_is_returned_without_host_path() {
    let root = tempfile::TempDir::new().unwrap();
    let path =
        super::osdmap_evidence::evidence_path(root.path(), "cluster-1", "osdmap-evidence.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"invalid").unwrap();
    let error = resolve(root.path(), "cluster-1", Some(8), 3).unwrap_err();
    assert!(matches!(
        error,
        PoolEvidenceError::OsdMap(OsdMapEvidenceError::Json)
    ));
    assert!(!error
        .to_string()
        .contains(root.path().to_string_lossy().as_ref()));
}
