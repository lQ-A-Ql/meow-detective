use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, VecDeque},
};

use domain::evidence_lineage::{
    AssertionIdentity, AssertionSemanticVersion, AvailabilityCheck, AvailabilityGap,
    EvidenceAvailability, EvidenceKind, EvidenceRef, UnavailableReason,
};
use rusqlite::{params, OptionalExtension};

use super::{EvidenceLineageRepo, LineageRepoError, LineageRepoResult};

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
    /// Reads current metadata only; immutable historical references remain unchanged.
    pub fn availability(&self, subject: &EvidenceRef) -> LineageRepoResult<EvidenceAvailability> {
        self.availability_with(subject, |_| None)
    }

    /// The application supplies installed evaluator versions; persistence resolves fixed inputs.
    pub fn availability_with(
        &self,
        subject: &EvidenceRef,
        evaluator: impl Fn(AvailabilityCheck<'_>) -> Option<UnavailableReason>,
    ) -> LineageRepoResult<EvidenceAvailability> {
        super::storage::consistent_read(self.conn, || {
            self.current_availability(subject, &evaluator, None)
        })
    }

    pub(super) fn availability_using(
        &self,
        subject: &EvidenceRef,
        version: &AssertionSemanticVersion,
    ) -> LineageRepoResult<EvidenceAvailability> {
        super::storage::consistent_read(self.conn, || {
            self.current_availability(subject, &|_| None, Some(version))
        })
    }

    fn current_availability(
        &self,
        subject: &EvidenceRef,
        evaluator: &impl Fn(AvailabilityCheck<'_>) -> Option<UnavailableReason>,
        verified: Option<&AssertionSemanticVersion>,
    ) -> LineageRepoResult<EvidenceAvailability> {
        super::storage::require_case(self.conn, subject.case_id())?;
        let mut pending = VecDeque::from([subject.clone()]);
        let mut visited = BTreeSet::new();
        let mut gaps = BTreeMap::new();
        let mut edges = 0usize;
        while let Some(reference) = pending.pop_front() {
            let key = reference.canonical_id()?;
            if !visited.insert(key.clone()) {
                continue;
            }
            if visited.len() > 4096 {
                return Err(LineageRepoError::Limit("availability references"));
            }
            let mut gap = match reference.object_version_id() {
                Some(_) => {
                    let (reason, parents) = self.object_availability(&reference, evaluator)?;
                    for parent in parents {
                        edges += 1;
                        if edges > 16384 {
                            return Err(LineageRepoError::Limit("availability edges"));
                        }
                        pending.push_back(EvidenceRef::source_revision(parent)?);
                    }
                    reason
                }
                None => self.reference_gap(&reference)?,
            };
            if let Some(identity) = reference.assertion_identity() {
                let version = if let Some(version) =
                    verified.filter(|version| version.identity() == identity)
                {
                    Some(Cow::Borrowed(version))
                } else {
                    self.version(identity.case_id(), identity.version_id())?
                        .map(|record| Cow::Owned(record.version))
                };
                if let Some(version) = version {
                    if version.identity() != identity {
                        return Err(LineageRepoError::Conflict("assertion identity"));
                    }
                    let subject = version.definition().subject.clone();
                    gap = gap
                        .or_else(|| evaluator(AvailabilityCheck::Assertion(version.definition())));
                    let inputs = self.required_inputs(&reference, &subject)?;
                    for input in std::iter::once(subject).chain(inputs) {
                        edges += 1;
                        if edges > 16384 {
                            return Err(LineageRepoError::Limit("availability edges"));
                        }
                        pending.push_back(input);
                    }
                } else {
                    gap = Some(UnavailableReason::Unlinked);
                }
            } else if matches!(
                reference.kind(),
                EvidenceKind::File
                    | EvidenceKind::Artifact
                    | EvidenceKind::Timeline
                    | EvidenceKind::Report
                    | EvidenceKind::Finding
            ) {
                for input in self.output_assertions(&reference)? {
                    edges += 1;
                    if edges > 16384 {
                        return Err(LineageRepoError::Limit("availability edges"));
                    }
                    pending.push_back(input);
                }
            }
            if let Some(reason) = gap {
                gaps.insert(key, AvailabilityGap::new(reference, reason)?);
            }
            if gaps.len() > 1024 {
                return Err(LineageRepoError::Limit("availability gaps"));
            }
        }
        if gaps.is_empty() {
            Ok(EvidenceAvailability::available())
        } else {
            Ok(EvidenceAvailability::unavailable(
                gaps.into_values().collect(),
            )?)
        }
    }

    pub(super) fn required_inputs(
        &self,
        assertion: &EvidenceRef,
        subject: &EvidenceRef,
    ) -> LineageRepoResult<Vec<EvidenceRef>> {
        self.required_inputs_with_record(assertion, subject, None)
    }

    pub(super) fn sql_required_inputs(
        &self,
        identity: &AssertionIdentity,
        subject: &EvidenceRef,
    ) -> LineageRepoResult<Vec<EvidenceRef>> {
        let mut statement = self.conn.prepare_cached(
            "SELECT reference.reference_json FROM evidence_support_links AS link
                INDEXED BY idx_evidence_support_links_required_assertion
             CROSS JOIN lineage_evidence_refs AS reference
             WHERE link.case_id=?1 AND link.assertion_version_id=?2
                AND link.subject_ref_id=?3 AND link.required=1
                AND reference.case_id=link.case_id AND reference.ref_id=link.input_ref_id
             ORDER BY link.ledger_sequence,link.link_id LIMIT 4097",
        )?;
        let rows = statement.query_map(
            params![
                identity.case_id(),
                identity.version_id(),
                subject.canonical_id()?
            ],
            |row| row.get::<_, String>(0),
        )?;
        rows.map(|row| super::storage::decode(&row?))
            .collect::<LineageRepoResult<Vec<_>>>()
    }

    pub(super) fn required_inputs_with_record(
        &self,
        assertion: &EvidenceRef,
        subject: &EvidenceRef,
        known_record: Option<&super::AssertionVersionRecord>,
    ) -> LineageRepoResult<Vec<EvidenceRef>> {
        let identity = assertion
            .assertion_identity()
            .ok_or(LineageRepoError::Invalid("assertion reference"))?;
        let mut inputs = self.sql_required_inputs(identity, subject)?;
        if inputs.is_empty()
            && matches!(
                subject.kind(),
                EvidenceKind::Artifact | EvidenceKind::Timeline
            )
        {
            let record = match known_record {
                Some(record) => Some(Cow::Borrowed(record)),
                None => self
                    .archive_version(identity.case_id(), identity.version_id())?
                    .map(Cow::Owned),
            };
            if let Some(record) = record {
                if record.version.identity() != identity
                    || &record.version.definition().subject != subject
                {
                    return Err(LineageRepoError::Conflict("archive input identity"));
                }
                if record.relation.requires_input() {
                    inputs.extend(record.version.definition().fixed_inputs.iter().cloned());
                }
            }
        }
        Ok(inputs)
    }

    pub(super) fn output_assertions(
        &self,
        reference: &EvidenceRef,
    ) -> LineageRepoResult<Vec<EvidenceRef>> {
        let mut outputs = self.sql_output_assertions(reference)?;
        if matches!(
            reference.kind(),
            EvidenceKind::Artifact | EvidenceKind::Timeline
        ) {
            self.archived_outputs(reference, &mut outputs)?;
        }
        Ok(outputs)
    }

    pub(super) fn output_assertions_with_records(
        &self,
        reference: &EvidenceRef,
        include_sql: bool,
    ) -> LineageRepoResult<Vec<(EvidenceRef, Option<super::AssertionVersionRecord>)>> {
        let mut outputs = if include_sql {
            self.sql_output_assertions(reference)?
                .into_iter()
                .map(|assertion| (assertion, None))
                .collect()
        } else {
            Vec::new()
        };
        if matches!(
            reference.kind(),
            EvidenceKind::Artifact | EvidenceKind::Timeline
        ) {
            self.archived_outputs_with_records(reference, &mut outputs)?;
        }
        Ok(outputs)
    }

    pub(super) fn sql_output_assertions(
        &self,
        reference: &EvidenceRef,
    ) -> LineageRepoResult<Vec<EvidenceRef>> {
        let mut statement = self.conn.prepare_cached(
            "SELECT DISTINCT version.logical_key,version.version_id FROM evidence_support_links AS link
                INDEXED BY idx_evidence_support_links_required_subject
             CROSS JOIN provenance_assertion_versions AS version
             WHERE link.case_id=?1 AND link.subject_ref_id=?2 AND link.required=1
                AND version.case_id=link.case_id AND version.version_id=link.assertion_version_id
             LIMIT 4097",
        )?;
        let rows = statement.query_map(
            params![reference.case_id(), reference.canonical_id()?],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )?;
        rows.map(|row| {
            let (logical_key, version_id) = row?;
            Ok(EvidenceRef::assertion(AssertionIdentity::new(
                reference.case_id(),
                logical_key,
                version_id,
            )?)?)
        })
        .collect::<LineageRepoResult<Vec<_>>>()
    }

    pub(super) fn reference_gap(
        &self,
        reference: &EvidenceRef,
    ) -> LineageRepoResult<Option<UnavailableReason>> {
        self.reference_gap_with_validation(reference, false, None)
    }

    pub(super) fn reference_gap_with_validation(
        &self,
        reference: &EvidenceRef,
        generation_verified: bool,
        registered: Option<&super::projection_registration::RegisteredReferences>,
    ) -> LineageRepoResult<Option<UnavailableReason>> {
        if let Some(source) = reference.source() {
            let current: Option<Option<u64>> = self
                .conn
                .prepare_cached(
                    "SELECT (SELECT MAX(revision) FROM source_revisions WHERE source_id=?1)
                     FROM data_sources WHERE id=?1 AND case_id=?2",
                )?
                .query_row(params![source.source_id, source.case_id], |row| row.get(0))
                .optional()?;
            let Some(revision) = current else {
                return Ok(Some(UnavailableReason::SourceDeleted));
            };
            if revision != Some(source.revision) {
                return Ok(Some(UnavailableReason::RevisionChanged));
            }
        }
        if reference.receipt_ref().is_none() && !generation_verified {
            if let Some(generation) = reference.generation() {
                match self.generation_availability(generation) {
                    Ok(()) => {}
                    Err(LineageRepoError::Binding(_) | LineageRepoError::NotFound(_)) => {
                        return Ok(Some(UnavailableReason::GenerationUnavailable))
                    }
                    Err(LineageRepoError::StaleRevision) => {
                        return Ok(Some(UnavailableReason::RevisionChanged))
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        if let Some(receipt) = reference.receipt_ref() {
            let id = reference.canonical_id()?;
            if self.receipt(receipt.generation().case_id(), &id)?.as_ref() != Some(receipt) {
                let known: bool = self.conn.query_row(
                    "SELECT EXISTS(SELECT 1 FROM lineage_generation_receipts WHERE case_id=?1 AND receipt_id=?2)",
                    params![reference.case_id(), receipt.id()], |row| row.get(0),
                )?;
                return Ok(Some(if known {
                    UnavailableReason::ReceiptMismatch
                } else {
                    UnavailableReason::ReceiptMissing
                }));
            }
            if matches!(
                receipt.kind(),
                domain::evidence_lineage::ReceiptKind::ReadVerification
                    | domain::evidence_lineage::ReceiptKind::SnapshotAnalysis
            ) {
                match self.native_receipt(receipt) {
                    Ok(_) => {}
                    Err(LineageRepoError::NotFound(_)) => {
                        return Ok(Some(UnavailableReason::ReceiptMissing))
                    }
                    Err(LineageRepoError::Binding(_) | LineageRepoError::Conflict(_)) => {
                        return Ok(Some(UnavailableReason::ReceiptMismatch))
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        if let Some(id) = reference.observation_id() {
            let exists:bool=self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM structure_observations WHERE case_id=?1 AND id=?2 AND state='published')",
                params![reference.case_id(),id.0],|row| row.get(0),
            )?;
            if !exists {
                return Ok(Some(UnavailableReason::NotCaptured));
            }
        }
        if matches!(
            reference.kind(),
            EvidenceKind::File
                | EvidenceKind::Artifact
                | EvidenceKind::Timeline
                | EvidenceKind::Report
                | EvidenceKind::Finding
        ) {
            let id = reference.canonical_id()?;
            if let Some(registered) = registered {
                if registered.contains(&id, reference)? {
                    return Ok(None);
                }
            }
            if self.bound_reference(reference, &id)?.is_none() {
                return Ok(Some(UnavailableReason::Unlinked));
            }
        }
        Ok(None)
    }

    fn generation_availability(
        &self,
        generation: &domain::evidence_lineage::GenerationRef,
    ) -> LineageRepoResult<()> {
        let receipt = self.generation_receipt(generation)?;
        match receipt.kind() {
            domain::evidence_lineage::ReceiptKind::ReadVerification
            | domain::evidence_lineage::ReceiptKind::SnapshotAnalysis => {
                self.native_receipt(&receipt).map(|_| ())
            }
            _ => super::receipt_validation::resolve(self.conn, &receipt),
        }
    }
}
