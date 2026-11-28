use std::{collections::BTreeSet, path::Path, sync::atomic::AtomicBool};

use domain::structure::{
    canonical_identity, NamespaceOrdering, NamespaceQuery, SourceRevisionRef, StructureAttemptRef,
};
use source_kernel::source_runtime::{
    namespace_snapshot::{
        FileNamespaceSnapshot, NamespaceSnapshotError, FILE_NAMESPACE_ORDERING_ID,
        FILE_NAMESPACE_PROJECTION,
    },
    snapshot_analysis::{SnapshotAnalysisProof, SnapshotAnalysisSession},
};

#[derive(Debug, thiserror::Error)]
pub enum NamespaceProcessingError {
    #[error(transparent)]
    Namespace(#[from] NamespaceSnapshotError),
    #[error(transparent)]
    Identity(#[from] domain::structure::CanonicalIdentityError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("namespace processing cursor or count is inconsistent")]
    InvalidPage,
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
    let mut namespace =
        FileNamespaceSnapshot::open(root, source.clone(), query, None, 4 * 1024 * 1024)?;
    let snapshot_id = namespace.snapshot_id().to_owned();
    let query_sha256 = namespace.query_sha256().to_owned();
    let target_id = canonical_identity(
        "source-namespace-processing-v1",
        &(source, &snapshot_id, &query_sha256),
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
        "fixed-namespace-catalog-v1".into(),
        "source-processing-v2".into(),
    )?;
    let mut cursor = None;
    let mut objects = 0u64;
    let mut pages = 0u64;
    loop {
        source_kernel::source_runtime::range_view::check_active(cancel, None)?;
        let page = namespace.page(cursor.as_deref())?;
        if page.first_ordinal != objects
            || page.snapshot_id != snapshot_id
            || page.query_sha256 != query_sha256
        {
            return Err(NamespaceProcessingError::InvalidPage);
        }
        objects = objects
            .checked_add(page.entries.len() as u64)
            .ok_or(NamespaceProcessingError::InvalidPage)?;
        pages = pages
            .checked_add(1)
            .ok_or(NamespaceProcessingError::InvalidPage)?;
        match (page.next_cursor, page.eof_witness) {
            (Some(next), None) => cursor = Some(next),
            (None, Some(eof)) => {
                source_kernel::source_runtime::range_view::check_active(cancel, None)?;
                return Ok(session.seal(&serde_json::json!({
                    "targetId": target_id, "sourceRevision": source, "snapshotId": snapshot_id,
                    "querySha256": query_sha256, "verifiedObjects": objects, "verifiedPages": pages,
                    "lastPageSha256": page.page_sha256, "eofWitness": eof,
                }))?);
            }
            _ => return Err(NamespaceProcessingError::InvalidPage),
        }
    }
}
