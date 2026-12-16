use std::{collections::BTreeSet, path::Path, sync::atomic::AtomicBool};

use domain::structure::{
    canonical_identity, NamespaceOrdering, NamespaceQuery, SourceRevisionRef, StructureAttemptRef,
};
use source_kernel::source_runtime::FileNamespaceSnapshot;
use source_kernel::source_runtime::NamespaceSnapshotError;
use source_kernel::source_runtime::SnapshotAnalysisProof;
use source_kernel::source_runtime::SnapshotAnalysisSession;
use source_kernel::source_runtime::FILE_NAMESPACE_ORDERING_ID;
use source_kernel::source_runtime::FILE_NAMESPACE_PROJECTION;

const VERIFIER: &str = "sealed-namespace-catalog-v1";
const POLICY: &str = "source-processing-v3";

#[derive(Debug, thiserror::Error)]
pub enum NamespaceProcessingError {
    #[error(transparent)]
    Namespace(#[from] NamespaceSnapshotError),
    #[error(transparent)]
    Identity(#[from] domain::structure::CanonicalIdentityError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub fn validate_namespace_for_processing(
    root: &Path,
    source: &SourceRevisionRef,
    cancel: &AtomicBool,
) -> Result<SnapshotAnalysisProof, NamespaceProcessingError> {
    let query = NamespaceQuery {
        filters: BTreeSet::new(),
        fields: BTreeSet::from([FILE_NAMESPACE_PROJECTION.into()]),
        ordering: NamespaceOrdering::Native {
            ordering_id: FILE_NAMESPACE_ORDERING_ID.into(),
        },
        page_size: 512,
        cursor: None,
    };
    source_kernel::source_runtime::check_active(cancel, None)?;
    let namespace =
        FileNamespaceSnapshot::open(root, source.clone(), query, None, 4 * 1024 * 1024)?;
    let snapshot_id = namespace.snapshot_id().to_owned();
    let query_sha256 = namespace.query_sha256().to_owned();
    let catalog = namespace.verified_catalog_identity(cancel)?;
    let target_id = canonical_identity(
        "source-namespace-processing-v1",
        &(source, &catalog, &query_sha256, VERIFIER, POLICY),
    )?;
    let session = SnapshotAnalysisSession::acquire(
        root,
        source,
        target_id.clone(),
        BTreeSet::from([snapshot_id.clone()]),
        StructureAttemptRef {
            attempt_id: uuid::Uuid::new_v4().to_string(),
            owner: "source-namespace-processing".into(),
        },
        VERIFIER.into(),
        POLICY.into(),
    )?;
    source_kernel::source_runtime::check_active(cancel, None)?;
    Ok(session.seal(&serde_json::json!({
        "targetId": target_id, "sourceRevision": source, "snapshotId": snapshot_id,
        "querySha256": query_sha256, "catalog": catalog,
    }))?)
}
