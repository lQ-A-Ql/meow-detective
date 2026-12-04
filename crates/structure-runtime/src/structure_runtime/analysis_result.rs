use import_core::native_processing_service::NativeProcessingResult;

use super::{native_processing::NATIVE_PROCESSING_ADAPTER, LayerAnalysisResult, RuntimeError};

impl LayerAnalysisResult {
    pub(super) fn publish_processing(
        &self,
        transaction: &rusqlite::Transaction<'_>,
    ) -> Result<(), RuntimeError> {
        if self.profile_id == NATIVE_PROCESSING_ADAPTER {
            let result: NativeProcessingResult = serde_json::from_value(self.details.clone())
                .map_err(|_| RuntimeError::InvalidOutput)?;
            import_core::native_processing_service::publish_processing_capability(
                transaction,
                &result,
                Some(&self.receipt),
            )
            .map_err(RuntimeError::ProcessingPublication)?;
        }
        Ok(())
    }

    pub fn processing_complete(&self) -> Result<Option<bool>, RuntimeError> {
        if self.profile_id != NATIVE_PROCESSING_ADAPTER {
            return Ok(None);
        }
        let result: NativeProcessingResult = serde_json::from_value(self.details.clone())
            .map_err(|_| RuntimeError::InvalidOutput)?;
        if result.source_revision != self.source_revision
            || self.receipt.source_revision != self.source_revision
        {
            return Err(RuntimeError::InvalidOutput);
        }
        Ok(Some(result.is_complete()))
    }
}
