use std::sync::atomic::AtomicBool;

use domain::evidence_lineage::{
    Confidence, EvidenceRef, EvidenceScope, GenerationRef, LineageRelationKind, VerificationKind,
};
use persistence_source::store::TimelineRecord;

use super::{
    definition::{self, Fact},
    encoded_fact::EncodedLineageFact,
    pages::LineageBinding,
    LineagePublicationResult,
};

pub(super) struct TimelineBatch<'a> {
    pub binding: &'a LineageBinding,
    pub generation: &'a GenerationRef,
    pub processing_kind: &'a serde_json::Value,
    pub cancel: &'a AtomicBool,
    pub deadline_unix_ms: Option<u64>,
}

impl TimelineBatch<'_> {
    pub fn prepare(
        &self,
        records: Vec<(TimelineRecord, EvidenceRef)>,
    ) -> LineagePublicationResult<Vec<EncodedLineageFact>> {
        super::record_batch::prepare(
            records,
            self.cancel,
            self.deadline_unix_ms,
            |(record, parent)| self.record(record, parent),
        )
    }

    fn record(
        &self,
        record: TimelineRecord,
        parent: EvidenceRef,
    ) -> LineagePublicationResult<EncodedLineageFact> {
        let raw = serde_json::to_value(&record)?;
        let digest = infrastructure::hashing::sha256_bytes(&serde_json::to_vec(&raw)?);
        definition::prepare(
            self.binding,
            Fact {
                subject: EvidenceRef::timeline(
                    self.generation.clone(),
                    domain::TimelineEventId(record.id),
                )?,
                predicate: "native-timeline-record",
                native_identity: None,
                scope: EvidenceScope::subject(),
                inputs: vec![parent.clone()],
                support_groups: vec![],
                native_versions: vec![],
                confidence: Confidence::Candidate,
                rule: "native-timeline-parent-v1",
                relation: LineageRelationKind::ContentDependency,
                verification: VerificationKind::MetadataAnalysis,
                coverage: None,
                payload: serde_json::json!({
                    "recordSha256":digest, "sourceObjectId":record.source_object_id,
                    "processingKind":self.processing_kind,
                    "eventParserId":record.parser_id,"eventParserVersion":record.parser_version,
                    "parentKind":parent.kind(),
                    "sourceEventReason":(parent.kind() == domain::evidence_lineage::EvidenceKind::SourceRevision)
                        .then_some("producer identifies the source revision"),
                }),
                record: Some(raw),
            },
        )
    }
}

#[cfg(test)]
#[path = "../../tests/unit/timeline_batch.rs"]
mod tests;
