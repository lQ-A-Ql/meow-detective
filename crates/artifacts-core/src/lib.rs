use chrono::Utc;
use domain::{Artifact, ArtifactFamily, ArtifactId, FileEntryId, TimelineEvent, TimelineEventId};
use serde_json::Value;
use std::collections::BTreeMap;
use uuid::Uuid;

mod context;

pub use context::{ArtifactCompanion, ArtifactContext};

pub trait ArtifactSink {
    fn write_artifact(&mut self, artifact: Artifact);
    fn write_timeline_event(&mut self, event: TimelineEvent);
}

pub struct ExtractorReport {
    pub artifacts_found: u32,
    pub timeline_events: u32,
    pub errors: Vec<String>,
}

pub trait ArtifactExtractor: Send + Sync {
    fn id(&self) -> &'static str;
    fn display_name(&self) -> &'static str;
    fn family(&self) -> ArtifactFamily;
    fn dependencies(&self) -> &'static [&'static str] {
        &[]
    }
    fn supports_path(&self, file_path: &str) -> bool;
    fn run(
        &self,
        ctx: ArtifactContext<'_>,
        sink: &mut dyn ArtifactSink,
    ) -> Result<ExtractorReport, String>;
    fn run_with_companions(
        &self,
        ctx: ArtifactContext<'_>,
        _companions: &[ArtifactCompanion],
        sink: &mut dyn ArtifactSink,
    ) -> Result<ExtractorReport, String> {
        self.run(ctx, sink)
    }
}

pub struct VecSink {
    pub artifacts: Vec<Artifact>,
    pub timeline_events: Vec<TimelineEvent>,
}

impl VecSink {
    pub fn new() -> Self {
        Self {
            artifacts: Vec::new(),
            timeline_events: Vec::new(),
        }
    }
}

impl Default for VecSink {
    fn default() -> Self {
        Self::new()
    }
}

impl ArtifactSink for VecSink {
    fn write_artifact(&mut self, artifact: Artifact) {
        self.artifacts.push(artifact);
    }
    fn write_timeline_event(&mut self, event: TimelineEvent) {
        self.timeline_events.push(event);
    }
}

pub fn new_artifact(
    family: &str,
    title: String,
    summary: String,
    source_id: Option<&FileEntryId>,
    attrs: BTreeMap<String, Value>,
) -> Artifact {
    Artifact {
        id: ArtifactId(Uuid::new_v4().to_string()),
        family: family.to_string(),
        title,
        summary,
        source_object_id: source_id.cloned(),
        extractor_id: None,
        extractor_version: None,
        confidence: None,
        source_attribution: None,
        created_at: Utc::now(),
        attrs,
    }
}

pub fn new_timeline_event(
    source_id: &FileEntryId,
    event_type: &str,
    ts: chrono::DateTime<Utc>,
    title: String,
    description: String,
    attrs: BTreeMap<String, Value>,
) -> TimelineEvent {
    TimelineEvent {
        id: TimelineEventId(Uuid::new_v4().to_string()),
        source_object_id: source_id.0.clone(),
        event_type: event_type.to_string(),
        timestamp: ts,
        title,
        description,
        parser_id: None,
        parser_version: None,
        confidence: None,
        source_attribution: None,
        attrs,
    }
}

#[cfg(test)]
#[path = "../tests/unit/lib.rs"]
mod tests;
