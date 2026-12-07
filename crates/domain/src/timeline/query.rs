use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone)]
pub struct TimelineRow {
    pub id: String,
    pub data_source_id: Option<String>,
    pub source_object_id: String,
    pub event_type: String,
    pub ts: String,
    pub title: String,
    pub description: String,
    pub parser_id: Option<String>,
    pub parser_version: Option<String>,
    pub confidence: Option<f32>,
    pub source_attribution: Option<String>,
    pub attrs: BTreeMap<String, serde_json::Value>,
    pub evidence_ref: Option<crate::evidence_lineage::EvidenceRef>,
    pub origin: Option<crate::query_page::ResultOrigin>,
    pub source_ref: Option<crate::evidence_lineage::EvidenceRef>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineFacetCount {
    pub value: String,
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineHistogramBucket {
    pub start_ts: String,
    pub end_ts: String,
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineFacets {
    pub total_events: u64,
    pub start_ts: Option<String>,
    pub end_ts: Option<String>,
    pub event_types: Vec<TimelineFacetCount>,
    pub data_sources: Vec<TimelineFacetCount>,
    pub histogram: Vec<TimelineHistogramBucket>,
}

#[derive(Debug, Clone)]
pub struct TimelineCluster {
    pub event_type: String,
    pub description: String,
    pub count: u64,
    pub first_ts: String,
    pub last_ts: String,
    pub sample_event_ids: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct TimelineStripe {
    pub clusters: Vec<TimelineCluster>,
    pub total_events: u64,
}

#[derive(Debug, Clone)]
pub struct TimelineAggregated {
    pub stripes_by_type: HashMap<String, TimelineStripe>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimelineProjectionState {
    Complete,
    Building,
    Deferred,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineProjectionSourceStatus {
    pub data_source_id: String,
    pub state: TimelineProjectionState,
    pub identity: Option<String>,
    pub inserted_events: u64,
    pub required_bytes: Option<u64>,
    pub available_bytes: Option<u64>,
    pub reason: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineProjectionStatus {
    pub state: TimelineProjectionState,
    pub sources: Vec<TimelineProjectionSourceStatus>,
}

#[derive(Debug, Clone)]
pub struct TimelineRequest {
    pub offset: u64,
    pub limit: u32,
    pub time_start: Option<String>,
    pub time_end: Option<String>,
    pub event_type: Option<String>,
    pub cursor: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TimelineFacetRequest {
    pub time_start: Option<String>,
    pub time_end: Option<String>,
    pub event_type: Option<String>,
    pub bucket_count: u32,
}
