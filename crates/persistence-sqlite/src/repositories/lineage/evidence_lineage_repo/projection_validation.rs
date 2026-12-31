use std::collections::BTreeSet;

use domain::{
    evidence_lineage::{AssertionSemanticVersion, EvidenceKind, EvidenceRef, GenerationRef},
    structure::SourceRevisionRef,
};

use super::{
    storage, EvidenceLineageRepo, LineageRepoError, LineageRepoResult, SnapshotExecutionEvidence,
};
mod memo;
mod repo;
mod timing;
use memo::{ReceiptInputMemo, ValidationMemo};

const MAX_VALIDATED_REFERENCES: usize = 4096;
const MAX_PENDING_REFERENCES: usize = 16384;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Requirement {
    Registered,
    Available,
    ReceiptInputs,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum ValidationKey {
    Reference(Requirement, String),
    Generation(String),
}

pub(super) enum PublicationValidation<'a> {
    Ordinary,
    Projection(
        &'a mut ProjectionValidation,
        Option<super::AssertionHeadChange>,
    ),
    Report(&'a super::report_publication::ReportInputProof),
}

#[derive(Clone, Copy, Default)]
pub(super) enum RootBinding {
    #[default]
    Unverified,
    File {
        has_sql_outputs: bool,
    },
    Subject {
        has_sql_outputs: bool,
    },
}

pub(super) enum KnownAssertion {
    Version(Box<super::AssertionVersionRecord>),
    Archived(Box<super::archive::ArchivedOutputAssertion>),
}

enum Visit {
    Enter(EvidenceRef, Option<String>, Option<KnownAssertion>),
    Complete(ValidationKey, Option<u64>),
    PopActive(ValidationKey),
    CompleteReceiptInputs(String),
}

pub(super) struct ProjectionValidation {
    pub(super) registered: super::projection_registration::RegisteredReferences,
    dependencies: Vec<SourceRevisionRef>,
    memo: ValidationMemo,
    receipt_inputs: ReceiptInputMemo,
    snapshot_checkpoint: Option<(Option<String>, Option<String>)>,
    archive_case: Option<String>,
    archive_generation: Option<GenerationRef>,
    changes: u64,
    timing: Option<timing::ValidationTiming>,
}

impl ProjectionValidation {
    pub(super) fn new(dependencies: Vec<SourceRevisionRef>, changes: u64) -> Self {
        Self {
            registered: Default::default(),
            dependencies,
            memo: ValidationMemo::new(MAX_VALIDATED_REFERENCES, MAX_PENDING_REFERENCES),
            receipt_inputs: ReceiptInputMemo::new(MAX_VALIDATED_REFERENCES),
            snapshot_checkpoint: None,
            archive_case: None,
            archive_generation: None,
            changes,
            timing: None,
        }
    }

    pub(super) fn start_timing(&mut self) {
        self.timing = tracing::enabled!(target: "meow_import_postprocess", tracing::Level::TRACE)
            .then(timing::ValidationTiming::default);
        self.memo.take_capacity_evictions();
        self.receipt_inputs.take_capacity_evictions();
    }

    pub(super) fn finish_timing(&mut self) {
        if let Some(timing) = self.timing.take() {
            timing.emit(
                self.memo.take_capacity_evictions(),
                self.receipt_inputs.take_capacity_evictions(),
            );
        }
    }

    pub(super) fn record_output_limit_hit(&mut self) {
        if let Some(timing) = &mut self.timing {
            timing.output_limit_hits += 1;
        }
    }

    pub(super) fn timing_clock(&self) -> Option<std::time::Instant> {
        self.timing.as_ref().map(|_| std::time::Instant::now())
    }

    pub(super) fn record_version_write(&mut self, start: Option<std::time::Instant>) {
        if let Some((timing, start)) = self.timing.as_mut().zip(start) {
            timing.version_write_elapsed += start.elapsed();
        }
    }

    pub(super) fn record_execution_write(&mut self, start: Option<std::time::Instant>) {
        if let Some((timing, start)) = self.timing.as_mut().zip(start) {
            timing.execution_write_elapsed += start.elapsed();
        }
    }

    pub(super) fn refresh(&mut self, changes: u64) -> bool {
        if self.changes == changes {
            return false;
        }
        if let Some(timing) = &mut self.timing {
            timing.refresh_resets += 1;
        }
        self.clear();
        true
    }

    pub(super) fn finish(&mut self, changes: u64, successful: bool) {
        if !successful {
            self.clear();
        }
        self.changes = changes;
    }

    pub(super) fn clear(&mut self) {
        self.registered.clear();
        self.memo.clear();
        self.receipt_inputs.clear();
        self.snapshot_checkpoint = None;
        self.end_archive_case();
    }

    pub(super) fn begin_archive_case<M: crate::CaseWriteMode>(
        &mut self,
        repository: &EvidenceLineageRepo<'_, M>,
        case: &str,
    ) -> LineageRepoResult<()> {
        storage::require_case(repository.conn, case)?;
        self.archive_case = Some(case.to_owned());
        Ok(())
    }

    pub(super) fn end_archive_case(&mut self) {
        self.archive_case = None;
        self.archive_generation = None;
    }

    pub(super) fn require_snapshot_checkpoint<M: crate::CaseAccessMode>(
        &mut self,
        repository: &EvidenceLineageRepo<'_, M>,
        link: &domain::evidence_lineage::ExecutionEvidenceLink,
        evidence: &SnapshotExecutionEvidence,
    ) -> LineageRepoResult<()> {
        if !self
            .snapshot_checkpoint
            .as_ref()
            .is_some_and(|(kind, profile)| {
                kind == &evidence.native_kind && profile == &evidence.analysis_profile
            })
        {
            repository.require_snapshot_checkpoint(link, evidence)?;
            self.snapshot_checkpoint = Some((
                evidence.native_kind.clone(),
                evidence.analysis_profile.clone(),
            ));
        }
        Ok(())
    }

    pub(super) fn invalidate_output_id(&mut self, id: &str) {
        self.memo
            .invalidate(&ValidationKey::Reference(Requirement::Available, id.into()));
    }

    pub(super) fn require_available<M: crate::CaseWriteMode>(
        &mut self,
        repository: &EvidenceLineageRepo<'_, M>,
        reference: &EvidenceRef,
    ) -> LineageRepoResult<()> {
        self.require(
            repository,
            reference,
            Requirement::Available,
            None,
            RootBinding::Unverified,
        )
    }

    // Skip only the root reference lookup already proved by this transaction.
    // Generation, current state and all descendants still use normal validation.
    pub(super) fn require_available_with_bound_root<M: crate::CaseWriteMode>(
        &mut self,
        repository: &EvidenceLineageRepo<'_, M>,
        reference: &EvidenceRef,
        has_sql_outputs: bool,
    ) -> LineageRepoResult<()> {
        debug_assert_eq!(reference.kind(), EvidenceKind::File);
        if !has_sql_outputs && self.archive_case.as_deref() == Some(reference.case_id()) {
            if let Some(generation) = reference
                .generation()
                .filter(|_| reference.receipt_ref().is_none())
            {
                // This transaction already proved the exact root body and the absence
                // of required outgoing links. Only its generation needs validation.
                return self.require_generation(repository, generation);
            }
        }
        self.require(
            repository,
            reference,
            Requirement::Available,
            None,
            RootBinding::File { has_sql_outputs },
        )
    }

    pub(super) fn require_receipt_inputs<M: crate::CaseWriteMode>(
        &mut self,
        repository: &EvidenceLineageRepo<'_, M>,
        reference: &EvidenceRef,
    ) -> LineageRepoResult<()> {
        if self.archive_case.as_deref() == Some(reference.case_id())
            && matches!(
                reference.kind(),
                EvidenceKind::File | EvidenceKind::Artifact | EvidenceKind::Timeline
            )
        {
            // These leaves have no assertion or object-version descendants.
            return repository.require_input_source(reference, &self.dependencies);
        }
        self.require(
            repository,
            reference,
            Requirement::ReceiptInputs,
            None,
            RootBinding::Unverified,
        )
    }

    pub(super) fn require_published<M: crate::CaseWriteMode>(
        &mut self,
        repository: &EvidenceLineageRepo<'_, M>,
        version: &AssertionSemanticVersion,
    ) -> LineageRepoResult<()> {
        let reference = EvidenceRef::assertion(version.identity().clone())?;
        self.require(
            repository,
            &reference,
            Requirement::Available,
            Some(version),
            RootBinding::Unverified,
        )?;
        self.require(
            repository,
            &reference,
            Requirement::ReceiptInputs,
            Some(version),
            RootBinding::Unverified,
        )
    }

    pub(super) fn require_available_archive_subject<M: crate::CaseWriteMode>(
        &mut self,
        repository: &EvidenceLineageRepo<'_, M>,
        subject: &EvidenceRef,
        has_sql_outputs: bool,
        proved_files: &[&EvidenceRef],
        preloaded_outputs: Option<Vec<super::archive::ArchivedOutputAssertion>>,
    ) -> LineageRepoResult<()> {
        let bound_root = if self.archive_case.as_deref() == Some(subject.case_id())
            && matches!(
                subject.kind(),
                EvidenceKind::Artifact | EvidenceKind::Timeline
            )
            && subject.generation().is_some()
            && subject.receipt_ref().is_none()
        {
            RootBinding::Subject { has_sql_outputs }
        } else {
            RootBinding::Unverified
        };
        self.require_with_proved_files(
            repository,
            subject,
            Requirement::Available,
            None,
            bound_root,
            proved_files,
            preloaded_outputs,
        )
    }

    pub(super) fn require<M: crate::CaseWriteMode>(
        &mut self,
        repository: &EvidenceLineageRepo<'_, M>,
        reference: &EvidenceRef,
        requirement: Requirement,
        published: Option<&AssertionSemanticVersion>,
        bound_root: RootBinding,
    ) -> LineageRepoResult<()> {
        self.require_with_proved_files(
            repository,
            reference,
            requirement,
            published,
            bound_root,
            &[],
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn require_with_proved_files<M: crate::CaseWriteMode>(
        &mut self,
        repository: &EvidenceLineageRepo<'_, M>,
        reference: &EvidenceRef,
        requirement: Requirement,
        published: Option<&AssertionSemanticVersion>,
        bound_root: RootBinding,
        proved_files: &[&EvidenceRef],
        preloaded_outputs: Option<Vec<super::archive::ArchivedOutputAssertion>>,
    ) -> LineageRepoResult<()> {
        let start = self.timing_clock();
        let result = self.walk_requirements(
            repository,
            reference,
            requirement,
            published,
            bound_root,
            proved_files,
            preloaded_outputs,
        );
        if let Some((timing, start)) = self.timing.as_mut().zip(start) {
            timing.record_check(requirement, start.elapsed());
        }
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn walk_requirements<M: crate::CaseWriteMode>(
        &mut self,
        repository: &EvidenceLineageRepo<'_, M>,
        reference: &EvidenceRef,
        requirement: Requirement,
        published: Option<&AssertionSemanticVersion>,
        mut bound_root: RootBinding,
        proved_files: &[&EvidenceRef],
        mut preloaded_outputs: Option<Vec<super::archive::ArchivedOutputAssertion>>,
    ) -> LineageRepoResult<()> {
        let archive_subject_walk = matches!(bound_root, RootBinding::Subject { .. });
        let mut pending = vec![Visit::Enter(reference.clone(), None, None)];
        let mut active = BTreeSet::new();
        while let Some(visit) = pending.pop() {
            let (reference, known_id, known_version) = match visit {
                Visit::Complete(key, ordinal) => {
                    active.remove(&key);
                    self.memo.complete(&key, ordinal);
                    continue;
                }
                Visit::PopActive(key) => {
                    active.remove(&key);
                    continue;
                }
                Visit::CompleteReceiptInputs(id) => {
                    self.receipt_inputs.remember(id.clone());
                    active.remove(&ValidationKey::Reference(Requirement::ReceiptInputs, id));
                    continue;
                }
                Visit::Enter(reference, known_id, known_version) => {
                    (reference, known_id, known_version)
                }
            };
            if requirement == Requirement::Available
                && !proved_files.is_empty()
                && reference.kind() == EvidenceKind::File
                && self.archive_case.as_deref() == Some(reference.case_id())
                && proved_files.contains(&&reference)
            {
                continue;
            }
            let id = match known_id {
                Some(id) => id,
                None => reference.canonical_id()?,
            };
            let key = ValidationKey::Reference(requirement, id.clone());
            let cached = match requirement {
                Requirement::ReceiptInputs => self.receipt_inputs.contains(&id),
                _ => self.memo.contains(&key),
            };
            if let Some(timing) = &mut self.timing {
                timing.record_visit(requirement, cached);
            }
            if cached || !active.insert(key.clone()) {
                continue;
            }
            if active.len() > MAX_VALIDATED_REFERENCES {
                return Err(LineageRepoError::Limit("projection active references"));
            }
            if self.archive_case.as_deref() != Some(reference.case_id()) {
                storage::require_case(repository.conn, reference.case_id())?;
            }
            let current_bound = std::mem::take(&mut bound_root);
            let root_outputs = if matches!(current_bound, RootBinding::Subject { .. }) {
                preloaded_outputs.take()
            } else {
                None
            };
            let children = self.resolve_requirement_children(
                repository,
                &reference,
                requirement,
                published,
                current_bound,
                known_version,
                root_outputs,
            )?;
            let skip_memo = archive_subject_walk
                && matches!(
                    reference.kind(),
                    EvidenceKind::Artifact | EvidenceKind::Timeline | EvidenceKind::Assertion
                );
            self.schedule_children(&mut pending, requirement, key, id, children, skip_memo)?;
        }
        Ok(())
    }

    pub(super) fn require_generation<M: crate::CaseAccessMode>(
        &mut self,
        repository: &EvidenceLineageRepo<'_, M>,
        generation: &GenerationRef,
    ) -> LineageRepoResult<()> {
        if self.archive_case.as_deref() == Some(generation.case_id()) {
            if self.archive_generation.as_ref() != Some(generation) {
                repository.require_generation(generation)?;
                self.archive_generation = Some(generation.clone());
            }
            return Ok(());
        }
        let key = ValidationKey::Generation(domain::structure::canonical_identity(
            "lineage-projection-generation-v1",
            generation,
        )?);
        if !self.memo.contains(&key) {
            repository.require_generation(generation)?;
            let ordinal = self.memo.track(key.clone(), BTreeSet::new());
            self.memo.complete(&key, ordinal);
        }
        Ok(())
    }
}
