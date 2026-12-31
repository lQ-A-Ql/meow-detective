use domain::{
    structure::{
        DigestVerification, StructureBootstrapObservationReceipt, StructureBootstrapReceipt,
    },
    DataSourceId,
};

use crate::repositories::{
    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
};

use super::{
    RunInputSourceReceipt, StructureRunInputError, StructureRunInputRepo, StructureRunInputResult,
    MAX_RUN_INPUT_BYTES,
};

impl<M: crate::CaseAccessMode> StructureRunInputRepo<'_, M> {
    pub(super) fn require_capture(
        &self,
        receipt: &StructureBootstrapReceipt,
        original_receipt: Option<&RunInputSourceReceipt>,
    ) -> StructureRunInputResult<()> {
        let source = &receipt.capture.source;
        let content = SourceRevisionRepo::<M>::from_conn(self.connection)
            .find_revision(source)?
            .ok_or(StructureRunInputError::StaleCapture)?;
        let kind = receipt.definition.source_kind.data_source_kind();
        let source_id = DataSourceId(source.source_id.clone());
        if content.acquisition_id != receipt.capture.acquisition_id
            || content.logical_size != receipt.logical.logical_size
            || content.logical_sha256_status != DigestVerification::Verified
            || content.logical_sha256.as_deref() != Some(receipt.logical.logical_sha256.as_str())
            || content.metadata_identity.as_deref()
                != Some(receipt.physical.metadata_identity.as_str())
            || DataSourceRepo::<M>::from_conn(self.connection).source_kind(&source_id)? != kind
            || receipt.physical.members.len() == 1
                && (content.container_sha256.as_deref()
                    != Some(receipt.physical.members[0].sha256.as_str())
                    || content.container_sha256_status != DigestVerification::Verified)
            || receipt.physical.members.len() != 1
                && (content.container_sha256.is_some()
                    || content.container_sha256_status != DigestVerification::Missing)
        {
            return Err(StructureRunInputError::StaleCapture);
        }
        self.require_original_receipt(&source_id, original_receipt, receipt)
    }

    pub(super) fn require_observation_capture(
        &self,
        receipt: &StructureBootstrapObservationReceipt,
        original_receipt: Option<&RunInputSourceReceipt>,
    ) -> StructureRunInputResult<()> {
        let source = &receipt.capture.source;
        let content = SourceRevisionRepo::<M>::from_conn(self.connection)
            .find_revision(source)?
            .ok_or(StructureRunInputError::StaleCapture)?;
        let id = DataSourceId(source.source_id.clone());
        if content != receipt.content
            || DataSourceRepo::<M>::from_conn(self.connection).source_kind(&id)?
                != receipt.definition.source_kind.data_source_kind()
        {
            return Err(StructureRunInputError::StaleCapture);
        }
        self.require_original_receipt(&id, original_receipt, receipt)
    }

    fn require_original_receipt<T: serde::de::DeserializeOwned + PartialEq>(
        &self,
        source_id: &DataSourceId,
        original_receipt: Option<&RunInputSourceReceipt>,
        receipt: &T,
    ) -> StructureRunInputResult<()> {
        let storage = DataSourceRepo::<M>::from_conn(self.connection)
            .find_storage(source_id)?
            .ok_or(StructureRunInputError::StaleCapture)?;
        let relative = format!("sources/{}/source.db", source_id.0);
        if source_id.0.is_empty()
            || !source_id
                .0
                .bytes()
                .all(|value| value.is_ascii_alphanumeric() || matches!(value, b'-' | b'_'))
            || storage.storage_model != "source_db"
            || storage
                .source_db_rel_path
                .as_deref()
                .map(|path| path.replace('\\', "/"))
                != Some(relative.clone())
        {
            return Err(StructureRunInputError::Authorization);
        }
        let original_receipt = original_receipt.ok_or(StructureRunInputError::StaleCapture)?;
        if original_receipt.source_id != source_id.0 {
            return Err(StructureRunInputError::Authorization);
        }
        if original_receipt.receipt_json.len() > MAX_RUN_INPUT_BYTES {
            return Err(StructureRunInputError::Limit);
        }
        let original: T = serde_json::from_str(&original_receipt.receipt_json)?;
        if original != *receipt {
            return Err(StructureRunInputError::StaleCapture);
        }
        Ok(())
    }
}
