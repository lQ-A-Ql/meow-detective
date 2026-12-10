use std::collections::{BTreeSet, VecDeque};

use domain::{
    evidence_lineage::{EvidenceKind, EvidenceRef, UnavailableReason},
    structure::SourceRevisionRef,
};

use super::{storage, EvidenceLineageRepo, LineageRepoError, LineageRepoResult};

const MAX_VALIDATED_REFERENCES: usize = 4096;
const MAX_PENDING_REFERENCES: usize = 16384;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Requirement {
    Registered,
    Available,
    ReceiptInputs,
}

type ValidationKey = (Requirement, String);

enum Visit {
    Enter(EvidenceRef),
    Complete(ValidationKey),
}

pub(super) struct ProjectionValidation {
    dependencies: Vec<SourceRevisionRef>,
    completed: BTreeSet<ValidationKey>,
    order: VecDeque<ValidationKey>,
    changes: u64,
}

impl ProjectionValidation {
    pub(super) fn new(dependencies: Vec<SourceRevisionRef>, changes: u64) -> Self {
        Self {
            dependencies,
            completed: BTreeSet::new(),
            order: VecDeque::new(),
            changes,
        }
    }

    pub(super) fn refresh(&mut self, changes: u64) -> bool {
        if self.changes == changes {
            return false;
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
        self.completed.clear();
        self.order.clear();
    }

    pub(super) fn require_available(
        &mut self,
        repository: &EvidenceLineageRepo<'_>,
        reference: &EvidenceRef,
    ) -> LineageRepoResult<()> {
        self.require(repository, reference, Requirement::Available)
    }

    pub(super) fn require_receipt_inputs(
        &mut self,
        repository: &EvidenceLineageRepo<'_>,
        reference: &EvidenceRef,
    ) -> LineageRepoResult<()> {
        self.require(repository, reference, Requirement::ReceiptInputs)
    }

    fn require(
        &mut self,
        repository: &EvidenceLineageRepo<'_>,
        reference: &EvidenceRef,
        requirement: Requirement,
    ) -> LineageRepoResult<()> {
        let mut pending = vec![Visit::Enter(reference.clone())];
        let mut active = BTreeSet::new();
        while let Some(visit) = pending.pop() {
            let reference = match visit {
                Visit::Complete(key) => {
                    active.remove(&key);
                    self.remember(key);
                    continue;
                }
                Visit::Enter(reference) => reference,
            };
            let key = (requirement, reference.canonical_id()?);
            if self.completed.contains(&key) || !active.insert(key.clone()) {
                continue;
            }
            if active.len() > MAX_VALIDATED_REFERENCES {
                return Err(LineageRepoError::Limit("projection active references"));
            }
            storage::require_case(repository.conn, reference.case_id())?;
            let children = match requirement {
                Requirement::Registered => {
                    repository.require_reference(&reference)?;
                    vec![]
                }
                Requirement::Available => repository.projection_available_inputs(&reference)?,
                Requirement::ReceiptInputs => {
                    repository.projection_receipt_inputs(&reference, &self.dependencies)?
                }
            };
            if children.len() > MAX_VALIDATED_REFERENCES
                || pending.len() + children.len() + 1 > MAX_PENDING_REFERENCES
            {
                return Err(LineageRepoError::Limit("projection pending references"));
            }
            pending.push(Visit::Complete(key));
            pending.extend(children.into_iter().rev().map(Visit::Enter));
        }
        Ok(())
    }

    fn remember(&mut self, key: ValidationKey) {
        if self.completed.insert(key.clone()) {
            self.order.push_back(key);
        }
        while self.completed.len() > MAX_VALIDATED_REFERENCES {
            if let Some(expired) = self.order.pop_front() {
                self.completed.remove(&expired);
            }
        }
    }
}

impl EvidenceLineageRepo<'_> {
    fn projection_available_inputs(
        &self,
        reference: &EvidenceRef,
    ) -> LineageRepoResult<Vec<EvidenceRef>> {
        if reference.assertion_identity().is_none() {
            self.require_reference(reference)?;
        }
        let (gap, mut inputs) = if reference.object_version_id().is_some() {
            let (gap, parents) = self.object_availability(reference, &|_| None)?;
            (
                gap,
                parents
                    .into_iter()
                    .map(EvidenceRef::source_revision)
                    .collect::<Result<Vec<_>, _>>()?,
            )
        } else {
            (self.reference_gap(reference)?, vec![])
        };
        if let Some(reason) = gap {
            return Err(if reason == UnavailableReason::RevisionChanged {
                LineageRepoError::StaleRevision
            } else {
                LineageRepoError::Binding("assertion input is unavailable")
            });
        }
        if let Some(identity) = reference.assertion_identity() {
            let record = self
                .version(identity.case_id(), identity.version_id())?
                .ok_or(LineageRepoError::NotFound("assertion reference"))?;
            if record.version.identity() != identity {
                return Err(LineageRepoError::Binding("assertion logical key"));
            }
            let subject = &record.version.definition().subject;
            inputs.push(subject.clone());
            inputs.extend(self.required_inputs(reference, subject)?);
        } else if matches!(
            reference.kind(),
            EvidenceKind::File
                | EvidenceKind::Artifact
                | EvidenceKind::Timeline
                | EvidenceKind::Report
                | EvidenceKind::Finding
        ) {
            inputs.extend(self.output_assertions(reference)?);
        }
        Ok(inputs)
    }

    fn projection_receipt_inputs(
        &self,
        reference: &EvidenceRef,
        dependencies: &[SourceRevisionRef],
    ) -> LineageRepoResult<Vec<EvidenceRef>> {
        self.require_input_source(reference, dependencies)?;
        let Some(identity) = reference.assertion_identity() else {
            return Ok(vec![]);
        };
        let record = self
            .version(identity.case_id(), identity.version_id())?
            .ok_or(LineageRepoError::NotFound("execution input assertion"))?;
        if record.version.identity() != identity {
            return Err(LineageRepoError::Binding("assertion logical key"));
        }
        Ok(std::iter::once(record.version.definition().subject.clone())
            .chain(record.version.definition().fixed_inputs.iter().cloned())
            .collect())
    }

    pub(super) fn store_publication_reference(
        &self,
        reference: &EvidenceRef,
        validation: Option<&mut ProjectionValidation>,
    ) -> LineageRepoResult<String> {
        if let Some(validation) = validation {
            if reference.assertion_identity().is_some() {
                validation.require_available(self, reference)?;
            } else {
                validation.require(self, reference, Requirement::Registered)?;
            }
            validation.require_receipt_inputs(self, reference)?;
            self.store_reference_body(reference)
        } else {
            self.store_reference(reference)
        }
    }
}
