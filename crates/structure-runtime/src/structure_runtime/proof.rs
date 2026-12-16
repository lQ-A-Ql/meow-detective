use std::{io, sync::Arc};

use domain::structure::{SourceRevisionRef, StructureAttemptRef, VerificationReceipt};
use source_kernel::source_runtime::{
    lease::SourceInvalidated, snapshot_analysis::SnapshotAnalysisProof,
    verification::ValidatedReceipt,
};

pub enum ActivityProof {
    Range(Arc<ValidatedReceipt>),
    Snapshot(Box<SnapshotAnalysisProof>),
}

impl ActivityProof {
    pub fn publication_guard(
        &self,
    ) -> source_kernel::source_runtime::publication_guard::SourcePublicationGuard {
        match self {
            Self::Range(proof) => proof.publication_guard(),
            Self::Snapshot(proof) => proof.publication_guard(),
        }
    }

    pub fn with_case_fence<T, E>(
        &self,
        connection: &mut persistence_sqlite::CaseWriteSession,
        operation: impl FnOnce(&mut persistence_sqlite::CaseWriteSession) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<persistence_sqlite::DbError> + From<io::Error>,
    {
        source_kernel::source_runtime::lease::SourcePublicationFence::with_case_guards(
            connection,
            vec![self.publication_guard()],
            operation,
        )
    }

    pub fn validate(&self) -> io::Result<()> {
        match self {
            Self::Range(proof) => proof.validate().map_err(|error| {
                if error.kind() == io::ErrorKind::Other && proof.validate_epoch().is_err() {
                    io::Error::other(SourceInvalidated)
                } else {
                    error
                }
            }),
            Self::Snapshot(proof) => proof.validate(),
        }
    }

    pub fn id(&self) -> &str {
        match self {
            Self::Range(proof) => &proof.receipt().id,
            Self::Snapshot(proof) => &proof.receipt().id,
        }
    }

    pub fn source_revision(&self) -> &SourceRevisionRef {
        match self {
            Self::Range(proof) => &proof.receipt().source_revision,
            Self::Snapshot(proof) => &proof.receipt().source_revision,
        }
    }

    pub fn attempt(&self) -> &StructureAttemptRef {
        match self {
            Self::Range(proof) => &proof.receipt().attempt,
            Self::Snapshot(proof) => &proof.receipt().attempt,
        }
    }

    pub fn output_sha256(&self) -> &str {
        match self {
            Self::Range(proof) => &proof.receipt().output_sha256,
            Self::Snapshot(proof) => &proof.receipt().output_sha256,
        }
    }

    pub fn read_receipt(&self) -> Option<&VerificationReceipt> {
        match self {
            Self::Range(proof) => Some(proof.receipt()),
            Self::Snapshot(_) => None,
        }
    }
}
