use std::sync::Arc;

use evidence_access::{
    bitlocker_runtime::BitLockerUnlockRegistry, file_service::PreviewRuntimeRegistry,
};
use structure_runtime::structure_runtime::RuntimeError;

#[derive(Clone)]
pub(crate) enum BitLockerReaderPort {
    Unavailable,
    Registered {
        preview: Arc<PreviewRuntimeRegistry>,
        registry: Arc<BitLockerUnlockRegistry>,
    },
}

impl BitLockerReaderPort {
    pub(super) fn runtime(
        &self,
    ) -> Result<(&Arc<PreviewRuntimeRegistry>, &Arc<BitLockerUnlockRegistry>), RuntimeError> {
        match self {
            Self::Unavailable => Err(RuntimeError::Target(
                domain::structure::TargetFailure::MissingEvidence {
                    requirement: domain::structure::EvidenceRequirement::DecryptionMaterial,
                },
            )),
            Self::Registered { preview, registry } => Ok((preview, registry)),
        }
    }
}
