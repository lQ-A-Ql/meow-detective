use super::super::super::{
    definition::{semantic_version, Fact},
    pages::{LineageBinding, PreparedFact},
    LineagePublicationError, LineagePublicationResult,
};
use super::super::spool::Event;
use crate::structure_runtime::ActivityDefinition;
use domain::{
    evidence_lineage::{
        AssertionIdentity, Confidence, EvidenceRef, EvidenceScope, LineageRelationKind,
        SupportGroup, SupportMember, SupportSemantics,
    },
    structure::{ByteRange, ByteRangeSet, VerificationReceipt},
};

pub(super) struct Aggregate<'a> {
    receipt: &'a VerificationReceipt,
    previous: Option<(AssertionIdentity, ByteRangeSet)>,
    next_range: usize,
    next_start: u64,
    complete: bool,
}

impl<'a> Aggregate<'a> {
    pub fn new(receipt: &'a VerificationReceipt) -> Self {
        Self {
            receipt,
            previous: None,
            next_range: 0,
            next_start: receipt.ranges.ranges()[0].start(),
            complete: true,
        }
    }

    pub fn incomplete(&mut self) {
        self.complete = false;
    }

    pub fn append(
        &mut self,
        activity: &ActivityDefinition,
        binding: &LineageBinding,
        event: &Event,
        content: &PreparedFact,
    ) -> LineagePublicationResult<Option<PreparedFact>> {
        if !self.complete {
            return Ok(None);
        }
        let range = event.record.attempt.range;
        let expected = self
            .receipt
            .ranges
            .ranges()
            .get(self.next_range)
            .ok_or(LineagePublicationError::Binding)?;
        if range.start() != self.next_start || range.end() > expected.end() {
            return Err(LineagePublicationError::Binding);
        }
        let mut verified = self.receipt.ranges.ranges()[..self.next_range].to_vec();
        verified.push(
            ByteRange::new(expected.start(), range.end() - expected.start())
                .map_err(|_| LineagePublicationError::Binding)?,
        );
        let coverage = ByteRangeSet::new(self.receipt.ranges.target_size(), verified)
            .map_err(|_| LineagePublicationError::Binding)?;
        let scope = EvidenceScope::bytes(coverage.clone())?;
        let mut members = vec![SupportMember::new(
            EvidenceRef::assertion(content.version.identity().clone())?,
            "executed-output",
            super::members::buffer_scope(range.length())?,
            None,
        )?];
        if let Some((identity, previous)) = &self.previous {
            members.push(SupportMember::new(
                EvidenceRef::assertion(identity.clone())?,
                "previous-output",
                EvidenceScope::bytes(previous.clone())?,
                None,
            )?);
        }
        let target = activity
            .subject
            .target()
            .ok_or(LineagePublicationError::Binding)?;
        let fact = Fact {
            subject: EvidenceRef::target(
                binding.receipt.generation().clone(),
                target
                    .identity()
                    .map_err(|_| LineagePublicationError::Binding)?,
            )?,
            predicate: "native-range-content",
            native_identity: Some(serde_json::to_string(&coverage)?),
            scope: EvidenceScope::bytes(self.receipt.ranges.clone())?,
            inputs: members
                .iter()
                .map(|member| member.evidence().clone())
                .collect(),
            support_groups: vec![SupportGroup::new(
                scope,
                SupportSemantics::AllRequired,
                members,
            )?],
            native_versions: content.version.definition().native_versions.clone(),
            confidence: Confidence::Corroborated,
            rule: "executed-native-range-support-v1",
            relation: LineageRelationKind::ContentDependency,
            verification: super::super::verification(self.receipt),
            coverage: None,
            payload: serde_json::json!({"ranges":coverage,"target":target,"lastRange":range,
                "supportCoordinates":"target_prefix_and_operation_output_bytes",
                "outputSha256":(coverage==self.receipt.ranges).then_some(&self.receipt.output_sha256)}),
            record: Some(
                serde_json::json!({"trace":self.receipt.native_trace,"lastSequence":event.record.attempt.sequence}),
            ),
        };
        let version = semantic_version(binding, &fact)?;
        self.previous = Some((version.identity().clone(), coverage));
        self.next_start = range.end();
        if range.end() == expected.end() {
            self.next_range += 1;
            self.next_start = self
                .receipt
                .ranges
                .ranges()
                .get(self.next_range)
                .map_or(0, |range| range.start());
        }
        Ok(Some(PreparedFact {
            version,
            relation: fact.relation,
            verification: fact.verification,
            coverage: None,
            record: fact.record,
        }))
    }

    pub fn finish(&self) -> LineagePublicationResult<()> {
        if self.complete
            && (self.next_range != self.receipt.ranges.ranges().len()
                || self
                    .previous
                    .as_ref()
                    .is_none_or(|(_, coverage)| coverage != &self.receipt.ranges))
        {
            return Err(LineagePublicationError::Binding);
        }
        Ok(())
    }
}
