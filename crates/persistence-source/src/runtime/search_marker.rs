//! Search projection generation marker stored in the source Fjall metadata keyspace.

use domain::evidence_lineage::GenerationRef;
use serde::{Deserialize, Serialize};

pub const SEARCH_PROJECTION_MARKER_SCHEMA_VERSION: u16 = 2;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchProjectionMarker {
    pub catalog_generation: GenerationRef,
    pub input_revision: String,
    pub generation: String,
    pub schema_version: u32,
    pub index_path: String,
}
