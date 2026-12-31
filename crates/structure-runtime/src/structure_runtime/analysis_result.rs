use crate::runs::NativeProcessingResult;
use serde::Deserialize;

use super::{native_processing::NATIVE_PROCESSING_ADAPTER, LayerAnalysisResult, RuntimeError};

impl LayerAnalysisResult {
    pub(super) fn processing_result(&self) -> Result<NativeProcessingResult, RuntimeError> {
        let result = NativeProcessingResult::deserialize(&self.details)?;
        if self.profile_id != NATIVE_PROCESSING_ADAPTER
            || result.source_revision != self.source_revision
            || self.receipt.source_revision != self.source_revision
        {
            return Err(RuntimeError::InvalidOutput);
        }
        Ok(result)
    }

    pub(super) fn publish_processing(
        &self,
        transaction: &persistence_sqlite::CaseWriteTx<'_>,
        owner: &domain::structure::RunOwner,
    ) -> Result<(), RuntimeError> {
        if self.profile_id == NATIVE_PROCESSING_ADAPTER {
            let result = self.processing_result()?;
            crate::runs::publish_processing_capability(transaction, &result, &self.receipt)?;
            if result.kind != crate::runs::NativeProcessingKind::Search {
                persistence_sqlite::repositories::StructureLifecycleRepo::new(transaction)
                    .request_case_projection(owner)?;
            }
        }
        Ok(())
    }

    pub fn processing_complete(&self) -> Result<Option<bool>, RuntimeError> {
        if self.profile_id != NATIVE_PROCESSING_ADAPTER {
            return Ok(None);
        }
        Ok(Some(self.processing_result()?.is_complete()))
    }
}
