use std::collections::BTreeSet;

use domain::{structure::SourceRevisionRef, DataSourcePlatform};
use persistence_source::store::SourceGenerationManifest;
use serde::{Deserialize, Serialize};

use super::NativeProcessingKind;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeProcessingCounts {
    pub catalog_records: u64,
    pub artifact_records: u64,
    pub timeline_records: u64,
    pub parser_records: u64,
    pub graph_nodes: u64,
    pub graph_edges: u64,
    pub indexed_documents: u64,
    pub scanned_inputs: u64,
    pub checkpoint_hits: u64,
    pub skipped_inputs: u64,
    pub failed_inputs: u64,
    pub retryable_failures: u64,
}

/// The catalog manifest and mutable record revisions retain their distinct meanings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeProcessingManifest {
    pub generation: String,
    pub catalog: SourceGenerationManifest,
    pub artifact_revision: u64,
    pub timeline_revision: u64,
    pub record_sets: Vec<NativeProcessingRecordSet>,
    pub selected_categories: BTreeSet<String>,
    pub covered_categories: BTreeSet<String>,
    pub baseline: Option<persistence_source::analysis_results::AnalysisResultRef>,
    pub plugin_policy: Option<String>,
    pub summary_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeProcessingRecordSet {
    pub collection: String,
    pub producer_policy: String,
    pub record_count: u64,
    pub records_sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeProcessingResult {
    pub source_revision: SourceRevisionRef,
    pub kind: NativeProcessingKind,
    #[serde(
        serialize_with = "serialize_platform",
        deserialize_with = "deserialize_platform"
    )]
    pub platform: DataSourcePlatform,
    pub counts: NativeProcessingCounts,
    pub diagnostics: Vec<String>,
    pub manifest: NativeProcessingManifest,
    pub details: serde_json::Value,
}

impl NativeProcessingResult {
    pub fn is_complete(&self) -> bool {
        self.counts.failed_inputs == 0 && self.counts.retryable_failures == 0
    }

    pub fn artifacts_complete(&self) -> bool {
        self.is_complete()
            && crate::import_pipeline::artifact_extraction_categories(self.platform).is_some_and(
                |categories| {
                    categories
                        .iter()
                        .all(|category| self.manifest.covered_categories.contains(*category))
                },
            )
    }
}

fn serialize_platform<S: serde::Serializer>(
    platform: &DataSourcePlatform,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(platform.as_storage_str())
}

fn deserialize_platform<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<DataSourcePlatform, D::Error> {
    let value = String::deserialize(deserializer)?;
    match value.as_str() {
        "windows" => Ok(DataSourcePlatform::Windows),
        "linux" => Ok(DataSourcePlatform::Linux),
        "android" => Ok(DataSourcePlatform::Android),
        "unknown" => Ok(DataSourcePlatform::Unknown),
        _ => Err(serde::de::Error::unknown_variant(
            &value,
            &["windows", "linux", "android", "unknown"],
        )),
    }
}

pub(crate) struct WorkOutput {
    pub generation: Option<persistence_source::store::SourceReadHandle>,
    pub counts: NativeProcessingCounts,
    pub diagnostics: Vec<String>,
    pub details: serde_json::Value,
}

impl WorkOutput {
    pub fn new(details: serde_json::Value) -> Self {
        Self {
            generation: None,
            counts: NativeProcessingCounts::default(),
            diagnostics: Vec::new(),
            details,
        }
    }
}
