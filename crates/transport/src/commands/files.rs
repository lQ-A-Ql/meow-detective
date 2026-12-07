use serde::{Deserialize, Serialize};

use super::validation::{validate_export_destination_path, MAX_PAGE_LIMIT};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum FileSortKeyDto {
    #[default]
    Name,
    Size,
    ModifiedAt,
    Ext,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum FileSortDirectionDto {
    #[default]
    Asc,
    Desc,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunDeletedRecoveryRequest {
    pub data_source_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub partition_index: Option<u32>,
}

impl RunDeletedRecoveryRequest {
    pub fn validate(&self) -> Result<(), String> {
        validate_data_source_id(&self.data_source_id)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListDeletedRecoveriesRequest {
    pub data_source_id: String,
    pub partition_index: u32,
    #[serde(default)]
    pub offset: u64,
    #[serde(default = "default_recovery_limit")]
    pub limit: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchDeletedRecoveriesByHashRequest {
    pub data_source_id: String,
    pub hash: String,
}

impl SearchDeletedRecoveriesByHashRequest {
    pub fn validate(&mut self) -> Result<(), String> {
        validate_data_source_id(&self.data_source_id)?;
        self.hash = self.hash.trim().to_ascii_lowercase();
        if !matches!(self.hash.len(), 32 | 40 | 64) {
            return Err("hash must be a 32, 40, or 64 character hexadecimal digest".to_string());
        }
        if !self
            .hash
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
        {
            return Err("hash must contain only hexadecimal characters".to_string());
        }
        Ok(())
    }

    pub fn algorithm(&self) -> Result<crate::dto::RecoveryHashAlgorithmDto, String> {
        match self.hash.len() {
            32 => Ok(crate::dto::RecoveryHashAlgorithmDto::Md5),
            40 => Ok(crate::dto::RecoveryHashAlgorithmDto::Sha1),
            64 => Ok(crate::dto::RecoveryHashAlgorithmDto::Sha256),
            _ => Err("hash must be a 32, 40, or 64 character hexadecimal digest".to_string()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadDeletedRecoveryRangeRequest {
    pub data_source_id: String,
    pub recovery_id: String,
    pub offset: u64,
    pub length: u32,
}

impl ReadDeletedRecoveryRangeRequest {
    pub fn validate(&mut self) -> Result<(), String> {
        validate_data_source_id(&self.data_source_id)?;
        validate_recovery_id(&self.recovery_id)?;
        if self.length == 0 {
            return Err("length must be greater than zero".to_string());
        }
        self.length = self.length.min(1024 * 1024);
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportDeletedRecoveryRequest {
    pub data_source_id: String,
    pub recovery_id: String,
    pub destination_path: String,
    #[serde(default)]
    pub overwrite: bool,
}

impl ExportDeletedRecoveryRequest {
    pub fn validate(&self) -> Result<(), String> {
        validate_data_source_id(&self.data_source_id)?;
        validate_recovery_id(&self.recovery_id)?;
        validate_export_destination_path(&self.destination_path)
    }
}

impl ListDeletedRecoveriesRequest {
    pub fn validate(&mut self) -> Result<(), String> {
        validate_data_source_id(&self.data_source_id)?;
        if self.limit == 0 {
            self.limit = default_recovery_limit();
        }
        self.limit = self.limit.min(MAX_PAGE_LIMIT);
        Ok(())
    }
}

fn default_recovery_limit() -> u32 {
    100
}

fn validate_data_source_id(value: &str) -> Result<(), String> {
    if value.is_empty()
        || value.len() > 256
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    {
        return Err("dataSourceId is invalid".to_string());
    }
    Ok(())
}

fn validate_recovery_id(value: &str) -> Result<(), String> {
    let hash = value
        .strip_prefix("recovery:")
        .ok_or_else(|| "recoveryId is invalid".to_string())?;
    if hash.len() != 64
        || !hash
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
    {
        return Err("recoveryId is invalid".to_string());
    }
    Ok(())
}
