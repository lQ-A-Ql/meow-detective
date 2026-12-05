use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GraphProvenanceKind {
    CorrelationRule,
    Timeline,
    CaseCrossSourceEntity,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct GraphProvenance {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schema_version: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<GraphProvenanceKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_rule_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_parser: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extraction_timestamp: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parser_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lead_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub match_signals: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub families: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entity_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub canonical_hash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data_source_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub peer_data_source_ids: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub projection_version: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum GraphProvenanceError {
    #[error("graph provenance JSON is invalid: {0}")]
    Json(#[from] serde_json::Error),
    #[error("graph provenance schema version is unsupported: {0}")]
    UnsupportedVersion(u16),
    #[error("timeline provenance event type is empty")]
    MissingEventType,
}

impl GraphProvenance {
    pub fn new(kind: GraphProvenanceKind) -> Self {
        Self {
            schema_version: Some(1),
            kind: Some(kind),
            ..Default::default()
        }
    }

    pub fn decode(raw: &str) -> Result<Self, GraphProvenanceError> {
        let raw = raw.trim();
        if let Some(event_type) = raw.strip_prefix("timeline:") {
            if event_type.is_empty() {
                return Err(GraphProvenanceError::MissingEventType);
            }
            return Ok(Self {
                event_type: Some(event_type.into()),
                ..Self::new(GraphProvenanceKind::Timeline)
            });
        }
        let provenance: Self = serde_json::from_str(raw)?;
        if let Some(version) = provenance.schema_version {
            if version != 1 {
                return Err(GraphProvenanceError::UnsupportedVersion(version));
            }
        }
        Ok(provenance)
    }

    pub fn encode(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }
}
