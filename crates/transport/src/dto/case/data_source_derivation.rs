use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataSourceDerivationParentDto {
    pub data_source_id: String,
    pub name: String,
    pub kind: String,
    pub revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataSourceDerivationLocatorDto {
    pub parent_data_source_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_file_id: Option<String>,
    pub nested_file_path: String,
    pub offset: u64,
    pub length: u64,
    pub probe_kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataSourceDerivationDto {
    pub relation_kind: String,
    pub parents: Vec<DataSourceDerivationParentDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locator: Option<DataSourceDerivationLocatorDto>,
}
