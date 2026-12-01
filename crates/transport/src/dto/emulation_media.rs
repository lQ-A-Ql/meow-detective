use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmulationMediaDto {
    pub data_source_id: String,
    pub name: String,
    pub kind: String,
    pub source_revision: u64,
    pub logical_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmulationMediaPlanDto {
    pub media: Vec<EmulationMediaDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub boot_data_source_id: Option<String>,
    pub firmware: String,
    pub blockers: Vec<String>,
}
