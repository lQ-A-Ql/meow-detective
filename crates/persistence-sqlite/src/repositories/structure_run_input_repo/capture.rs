use domain::{
    structure::{
        DigestVerification, StructureBootstrapObservationReceipt, StructureBootstrapReceipt,
    },
    DataSourceId,
};

use crate::repositories::{
    datasource_repo::DataSourceRepo, source_meta_repo::SourceMetaRepo,
    source_revision_repo::SourceRevisionRepo,
};

use super::{StructureRunInputError, StructureRunInputRepo, StructureRunInputResult};

impl StructureRunInputRepo<'_> {
    pub(super) fn require_capture(
        &self,
        receipt: &StructureBootstrapReceipt,
    ) -> StructureRunInputResult<()> {
        let source = &receipt.capture.source;
        let content = SourceRevisionRepo::new(self.connection)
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
            || DataSourceRepo::new(self.connection).source_kind(&source_id)? != kind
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
        self.require_original_receipt(&source_id, "structure-bootstrap:receipt:v1", receipt)
    }

    pub(super) fn require_observation_capture(
        &self,
        receipt: &StructureBootstrapObservationReceipt,
    ) -> StructureRunInputResult<()> {
        let source = &receipt.capture.source;
        let content = SourceRevisionRepo::new(self.connection)
            .find_revision(source)?
            .ok_or(StructureRunInputError::StaleCapture)?;
        let id = DataSourceId(source.source_id.clone());
        if content != receipt.content
            || DataSourceRepo::new(self.connection).source_kind(&id)?
                != receipt.definition.source_kind.data_source_kind()
        {
            return Err(StructureRunInputError::StaleCapture);
        }
        self.require_original_receipt(&id, "structure-bootstrap:observation-receipt:v1", receipt)
    }

    fn require_original_receipt<T: serde::de::DeserializeOwned + PartialEq>(
        &self,
        source_id: &DataSourceId,
        key: &str,
        receipt: &T,
    ) -> StructureRunInputResult<()> {
        let storage = DataSourceRepo::new(self.connection)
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
        let root = crate::case_root_from_connection(self.connection)?
            .ok_or(StructureRunInputError::Authorization)?
            .canonicalize()
            .map_err(crate::DbError::from)?;
        let database = root
            .join(relative)
            .canonicalize()
            .map_err(crate::DbError::from)?;
        if !database.starts_with(&root) {
            return Err(StructureRunInputError::Authorization);
        }
        let control = crate::open_existing_source_read_only(&database)?;
        let json = SourceMetaRepo::new(&control)
            .read(key)?
            .ok_or(StructureRunInputError::StaleCapture)?;
        let original: T = serde_json::from_str(&json)?;
        if original != *receipt {
            return Err(StructureRunInputError::StaleCapture);
        }
        Ok(())
    }
}
