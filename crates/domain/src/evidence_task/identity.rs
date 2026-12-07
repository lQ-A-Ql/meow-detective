use crate::{evidence_lineage::EvidenceRef, structure::SourceBinding};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RegistrySessionInput {
    pub file_ref: EvidenceRef,
    pub session_id: String,
    pub source_fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum TaskInputIdentity {
    Source {
        binding: SourceBinding,
        input_fingerprint: String,
    },
    RegistrySession {
        binding: SourceBinding,
        session: RegistrySessionInput,
    },
}

impl TaskInputIdentity {
    pub fn binding(&self) -> &SourceBinding {
        match self {
            Self::Source { binding, .. } | Self::RegistrySession { binding, .. } => binding,
        }
    }
}
