use domain::structure::SourceCaptureRef;
use serde::{Deserialize, Serialize};

use super::BitLockerCatalogError;

const ACTION_PREFIX: &str = "bitlocker-catalog-action-v1:";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BitLockerCatalogSelection {
    pub capture: SourceCaptureRef,
    pub partition_index: u32,
    pub metadata_fingerprint: String,
}

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "selection",
    rename_all = "snake_case",
    deny_unknown_fields
)]
enum CatalogAction {
    UnlockedPartitionCatalog(BitLockerCatalogSelection),
}

impl BitLockerCatalogSelection {
    pub fn validate(&self) -> Result<(), BitLockerCatalogError> {
        self.capture
            .validate()
            .map_err(|_| BitLockerCatalogError::Identity)?;
        let mut digest = [0; 16];
        hex::decode_to_slice(&self.metadata_fingerprint, &mut digest)
            .map_err(|_| BitLockerCatalogError::Identity)?;
        Ok(())
    }

    pub fn request_hint(&self) -> Result<String, BitLockerCatalogError> {
        self.validate()?;
        Ok(format!(
            "{ACTION_PREFIX}{}",
            serde_json::to_string(&CatalogAction::UnlockedPartitionCatalog(self.clone()))?
        ))
    }

    pub fn from_request_hint(hint: &str) -> Result<Option<Self>, BitLockerCatalogError> {
        let Some(body) = hint.strip_prefix(ACTION_PREFIX) else {
            return Ok(None);
        };
        let CatalogAction::UnlockedPartitionCatalog(selection) = serde_json::from_str(body)?;
        selection.validate()?;
        if selection.request_hint()? != hint {
            return Err(BitLockerCatalogError::Identity);
        }
        Ok(Some(selection))
    }
}
