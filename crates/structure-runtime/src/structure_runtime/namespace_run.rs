use std::{path::Path, sync::atomic::AtomicBool};

use domain::structure::{
    canonical_identity, ByteRange, NamespaceQuery, SourceRevisionRef, StructureAttemptRef,
    StructureResourcePolicy,
};
use persistence_source::analysis_results::{
    AnalysisResultError, AnalysisResultRef, AnalysisResultScope, SourcePageStorage,
};
use persistence_sqlite::repositories::NamespaceCheckpointRecord;
use persistence_sqlite::repositories::StructureNamespaceCheckpointRepo;
use serde::Serialize;
use source_kernel::source_runtime::FileNamespaceSnapshot;
use source_kernel::source_runtime::NamespaceCheckpoint;
use source_kernel::source_runtime::NamespaceSnapshotError;
use source_kernel::source_runtime::FILE_NAMESPACE_ORDERING_ID;

mod page;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NamespaceRunMode {
    Inventory,
    VerifyContent { ranges: Option<Vec<ByteRange>> },
}

pub struct NamespaceRunRequest {
    pub source: SourceRevisionRef,
    pub query: NamespaceQuery,
    pub root_id: Option<String>,
    pub mode: NamespaceRunMode,
    pub policy: StructureResourcePolicy,
    pub run_id: String,
    pub attempt: StructureAttemptRef,
}

pub struct NamespaceRun {
    request: NamespaceRunRequest,
    namespace: FileNamespaceSnapshot,
    checkpoint: NamespaceCheckpointRecord,
    last_output: Option<AnalysisResultRef>,
    pages: Option<SourcePageStorage>,
}

#[derive(Debug, Clone)]
pub struct NamespaceRunReport {
    pub checkpoint: NamespaceCheckpointRecord,
    pub last_output: Option<AnalysisResultRef>,
}

impl NamespaceRun {
    pub fn open(
        connection: &mut persistence_sqlite::CaseWriteSession,
        root: &Path,
        request: NamespaceRunRequest,
    ) -> Result<Self, NamespaceRunError> {
        request.policy.validate()?;
        if request.query.page_size > request.policy.page_rows
            || request.run_id.trim().is_empty()
            || matches!(
                &request.mode,
                NamespaceRunMode::VerifyContent { ranges: Some(_) }
            ) && request.root_id.is_none()
        {
            return Err(NamespaceRunError::InvalidRequest);
        }
        let namespace = FileNamespaceSnapshot::open(
            root,
            request.source.clone(),
            request.query.clone(),
            request.root_id.as_deref(),
            request.policy.page_bytes,
        )?;
        let target_id = canonical_identity(
            "namespace-run-target-v1",
            &(
                &request.source,
                namespace.snapshot_id(),
                namespace.query_sha256(),
                &request.mode,
            ),
        )?;
        let initial = NamespaceCheckpointRecord {
            case_id: request.source.case_id.clone(),
            run_id: request.run_id.clone(),
            target_id,
            snapshot_id: namespace.snapshot_id().into(),
            query_sha256: namespace.query_sha256().into(),
            ordering_id: FILE_NAMESPACE_ORDERING_ID.into(),
            attempt_id: request.attempt.attempt_id.clone(),
            owner_id: request.attempt.owner.clone(),
            next_page: 0,
            next_ordinal: 0,
            verified_objects: 0,
            next_cursor: None,
            eof: false,
            last_page_sha256: None,
            output_receipt: None,
        };
        let repository = StructureNamespaceCheckpointRepo::new(connection);
        repository.insert_pending(&initial)?;
        let checkpoint = repository
            .get(&initial.case_id, &initial.run_id, &initial.target_id)?
            .ok_or(NamespaceRunError::LostOwner)?;
        if checkpoint.attempt_id != initial.attempt_id || checkpoint.owner_id != initial.owner_id {
            return Err(NamespaceRunError::LostOwner);
        }
        let mut result = Self {
            request,
            namespace,
            checkpoint,
            last_output: None,
            pages: None,
        };
        result.restore(root)?;
        Ok(result)
    }

    fn restore(&mut self, root: &Path) -> Result<(), NamespaceRunError> {
        let Some(receipt) = self.checkpoint.output_receipt.clone() else {
            return Ok(());
        };
        let stored = self
            .page_storage(root)?
            .read_result(&receipt)
            .map_err(|error| {
                match error {
                    // A receipt from another attempt cannot bind this checkpoint, even
                    // when the attempt-scoped store rejects it before reading the body.
                    AnalysisResultError::AttemptMismatch => NamespaceRunError::InvalidCheckpoint,
                    error => NamespaceRunError::Storage(error),
                }
            })?;
        if stored.receipt.target_id != self.checkpoint.target_id
            || stored.receipt.attempt != self.request.attempt
            || stored.receipt.input_capability_ids
                != std::collections::BTreeSet::from([self.checkpoint.snapshot_id.clone()])
            || stored.output["snapshotId"] != self.checkpoint.snapshot_id
            || stored.output["querySha256"] != self.checkpoint.query_sha256
            || stored.output["nextOrdinal"].as_u64() != Some(self.checkpoint.next_ordinal)
        {
            return Err(NamespaceRunError::InvalidCheckpoint);
        }
        self.last_output = Some(stored.reference);
        let page: source_kernel::source_runtime::NamespaceSnapshotPage =
            serde_json::from_value(stored.output["page"].clone())?;
        if page.next_cursor != self.checkpoint.next_cursor
            || Some(&page.page_sha256) != self.checkpoint.last_page_sha256.as_ref()
            || page.first_ordinal.checked_add(page.entries.len() as u64)
                != Some(self.checkpoint.next_ordinal)
            || page.eof_witness.is_some() != self.checkpoint.eof
            || page.snapshot_id != self.checkpoint.snapshot_id
            || page.query_sha256 != self.checkpoint.query_sha256
        {
            return Err(NamespaceRunError::InvalidCheckpoint);
        }
        if self.checkpoint.eof {
            return Ok(());
        }
        let resume: NamespaceCheckpoint = serde_json::from_value(stored.output["resume"].clone())?;
        if Some(&resume.cursor) != self.checkpoint.next_cursor.as_ref()
            || Some(&resume.last_page_sha256) != self.checkpoint.last_page_sha256.as_ref()
        {
            return Err(NamespaceRunError::InvalidCheckpoint);
        }
        self.namespace = FileNamespaceSnapshot::resume_from_checkpoint(
            root,
            self.request.source.clone(),
            self.request.query.clone(),
            self.request.root_id.as_deref(),
            self.request.policy.page_bytes,
            &resume,
        )?;
        Ok(())
    }

    fn page_storage(&mut self, root: &Path) -> Result<&SourcePageStorage, NamespaceRunError> {
        match &mut self.pages {
            Some(pages) => Ok(pages),
            slot @ None => Ok(slot.insert(SourcePageStorage::open(
                root,
                &self.request.source,
                AnalysisResultScope::PublishedGeneration,
                &self.request.attempt,
            )?)),
        }
    }

    pub fn advance(
        &mut self,
        connection: &mut persistence_sqlite::CaseWriteSession,
        root: &Path,
        cancel: &AtomicBool,
    ) -> Result<bool, NamespaceRunError> {
        if self.checkpoint.eof {
            self.namespace.validate_current()?;
            return Ok(false);
        }
        page::advance(self, connection, root, cancel)?;
        Ok(true)
    }

    pub fn report(&self) -> NamespaceRunReport {
        NamespaceRunReport {
            checkpoint: self.checkpoint.clone(),
            last_output: self.last_output.clone(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum NamespaceRunError {
    #[error("namespace traversal request is invalid")]
    InvalidRequest,
    #[error("namespace traversal output does not match the committed checkpoint")]
    InvalidCheckpoint,
    #[error("namespace page output requires {required} bytes, exceeding limit {limit}")]
    OutputBytes { required: u64, limit: u64 },
    #[error("namespace traversal no longer owns the checkpoint")]
    LostOwner,
    #[error(transparent)]
    Namespace(#[from] NamespaceSnapshotError),
    #[error(transparent)]
    File(#[from] super::namespace_file_verifier::NamespaceFileVerificationError),
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Storage(#[from] persistence_source::analysis_results::AnalysisResultError),
    #[error(transparent)]
    Identity(#[from] domain::structure::CanonicalIdentityError),
    #[error(transparent)]
    Policy(#[from] domain::structure::StructureRequestError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}
