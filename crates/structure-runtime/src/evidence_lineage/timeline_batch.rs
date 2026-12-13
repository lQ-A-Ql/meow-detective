use std::sync::atomic::AtomicBool;

use domain::evidence_lineage::{
    Confidence, EvidenceRef, EvidenceScope, GenerationRef, LineageRelationKind, VerificationKind,
};
use persistence_source::fjall::TimelineRecord;
use rayon::prelude::*;
use source_kernel::resource_budget::{current_pool, ResourceError, ResourcePermit, Resources};

use super::{
    definition::{self, Fact},
    pages::{LineageBinding, PreparedFact},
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
    ) -> LineagePublicationResult<Vec<PreparedFact>> {
        let pool = current_pool();
        if records.is_empty() {
            return Ok(Vec::new());
        }
        let _caller = pool.acquire(
            Resources {
                cpu: 1,
                ..Default::default()
            },
            Some(self.cancel),
        )?;
        let mut permits = Vec::<ResourcePermit>::new();
        let available = pool.available();
        let desired = records
            .len()
            .min(available.cpu.min(available.workers) as usize + 1);
        for _ in 1..desired {
            match pool.acquire(
                Resources {
                    cpu: 1,
                    workers: 1,
                    ..Default::default()
                },
                None,
            ) {
                Ok(permit) => permits.push(permit),
                Err(ResourceError::Busy) => break,
                Err(error) => return Err(error.into()),
            }
        }
        let lanes = permits.len() + 1;
        if lanes == 1 {
            return records
                .into_iter()
                .map(|(record, parent)| self.record(record, parent))
                .collect();
        }
        let chunk = records.len().div_ceil(lanes);
        let batches = records
            .into_iter()
            .fold(Vec::<Vec<_>>::new(), |mut chunks, record| {
                if chunks.last().is_none_or(|current| current.len() == chunk) {
                    chunks.push(Vec::with_capacity(chunk));
                }
                chunks.last_mut().expect("batch was created").push(record);
                chunks
            });
        let completed = batches
            .into_par_iter()
            .map(|batch| {
                let _scope = pool.enter();
                batch
                    .into_iter()
                    .map(|(record, parent)| self.record(record, parent))
                    .collect::<LineagePublicationResult<Vec<_>>>()
            })
            .collect::<Vec<_>>();
        completed
            .into_iter()
            .try_fold(Vec::new(), |mut ordered, result| {
                ordered.extend(result?);
                Ok(ordered)
            })
    }

    fn record(
        &self,
        record: TimelineRecord,
        parent: EvidenceRef,
    ) -> LineagePublicationResult<PreparedFact> {
        evidence_core::reader::check_read_control(self.cancel, self.deadline_unix_ms)?;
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
