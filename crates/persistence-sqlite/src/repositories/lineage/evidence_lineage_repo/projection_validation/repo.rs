use domain::{
    evidence_lineage::{
        AssertionSemanticVersion, EvidenceKind, EvidenceRef, GenerationRef, UnavailableReason,
    },
    structure::SourceRevisionRef,
};

use super::super::{
    projection_registration::RegisteredReferences, EvidenceLineageRepo, LineageRepoError,
    LineageRepoResult,
};
use super::{timing, PublicationValidation, Requirement, RootBinding};

impl super::ProjectionValidation {
    pub(super) fn schedule_children(
        &mut self,
        pending: &mut Vec<super::Visit>,
        requirement: Requirement,
        key: super::ValidationKey,
        id: String,
        children: Vec<(EvidenceRef, Option<super::KnownAssertion>)>,
        skip_memo: bool,
    ) -> LineageRepoResult<()> {
        if children.len() > super::MAX_VALIDATED_REFERENCES
            || pending.len() + children.len() + 1 > super::MAX_PENDING_REFERENCES
        {
            return Err(LineageRepoError::Limit("projection pending references"));
        }
        if requirement == Requirement::ReceiptInputs {
            // Immutable assertion/object bindings stay valid after child eviction.
            pending.push(super::Visit::CompleteReceiptInputs(id));
            pending.extend(
                children
                    .into_iter()
                    .rev()
                    .map(|(child, _)| super::Visit::Enter(child, None, None)),
            );
            return Ok(());
        }
        if skip_memo {
            pending.push(super::Visit::PopActive(key));
            pending.extend(
                children
                    .into_iter()
                    .rev()
                    .map(|(child, version)| super::Visit::Enter(child, None, version)),
            );
            return Ok(());
        }
        let mut dependencies = std::collections::BTreeSet::new();
        let children = children
            .into_iter()
            .map(|(child, version)| {
                let id = child.canonical_id()?;
                dependencies.insert(super::ValidationKey::Reference(requirement, id.clone()));
                Ok(super::Visit::Enter(child, Some(id), version))
            })
            .collect::<LineageRepoResult<Vec<_>>>()?;
        let ordinal = self.memo.track(key.clone(), dependencies);
        pending.push(super::Visit::Complete(key, ordinal));
        pending.extend(children.into_iter().rev());
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn resolve_requirement_children<M: crate::CaseWriteMode>(
        &mut self,
        repository: &EvidenceLineageRepo<'_, M>,
        reference: &EvidenceRef,
        requirement: Requirement,
        published: Option<&AssertionSemanticVersion>,
        bound_root: RootBinding,
        known_version: Option<super::KnownAssertion>,
        preloaded_outputs: Option<Vec<super::super::archive::ArchivedOutputAssertion>>,
    ) -> LineageRepoResult<Vec<(EvidenceRef, Option<super::KnownAssertion>)>> {
        match requirement {
            Requirement::Registered => {
                repository.require_reference(reference)?;
                Ok(vec![])
            }
            Requirement::Available => {
                let generation = reference
                    .generation()
                    .filter(|_| reference.receipt_ref().is_none());
                if let Some(generation) = generation {
                    self.require_generation(repository, generation)?;
                }
                repository.projection_available_inputs(
                    reference,
                    published,
                    generation,
                    &self.registered,
                    self.timing.as_mut(),
                    bound_root,
                    known_version,
                    preloaded_outputs,
                )
            }
            Requirement::ReceiptInputs => Ok(repository
                .projection_receipt_inputs(reference, &self.dependencies, published)?
                .into_iter()
                .map(|child| (child, None))
                .collect()),
        }
    }
}

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn projection_available_inputs(
        &self,
        reference: &EvidenceRef,
        published: Option<&AssertionSemanticVersion>,
        generation: Option<&GenerationRef>,
        registered: &RegisteredReferences,
        timing: Option<&mut timing::ValidationTiming>,
        bound_root: RootBinding,
        known_version: Option<super::KnownAssertion>,
        preloaded_outputs: Option<Vec<super::super::archive::ArchivedOutputAssertion>>,
    ) -> LineageRepoResult<Vec<(EvidenceRef, Option<super::KnownAssertion>)>>
    where
        M: crate::CaseWriteMode,
    {
        // The archive checks this exact root body before this walk. The caller's
        // generation proof has also checked current revision in this write view.
        // Neither proof applies to descendants or to ordinary availability reads.
        let proved_file = matches!(bound_root, RootBinding::File { .. })
            && reference.kind() == EvidenceKind::File
            && generation.is_some();
        let proved_subject = matches!(bound_root, RootBinding::Subject { .. })
            && matches!(
                reference.kind(),
                EvidenceKind::Artifact | EvidenceKind::Timeline
            )
            && generation.is_some();
        let proved_root = proved_file || proved_subject;
        if !proved_root && reference.assertion_identity().is_none() {
            self.require_reference_with_generation(reference, generation)?;
        }
        let (gap, mut inputs) = if proved_root {
            (None, vec![])
        } else if reference.object_version_id().is_some() {
            let (gap, parents) = self.object_availability(reference, &|_| None)?;
            (
                gap,
                parents
                    .into_iter()
                    .map(|parent| EvidenceRef::source_revision(parent).map(|r| (r, None)))
                    .collect::<Result<Vec<_>, _>>()?,
            )
        } else {
            (
                self.reference_gap_with_validation(
                    reference,
                    generation.is_some(),
                    Some(registered),
                )?,
                vec![],
            )
        };
        if let Some(reason) = gap {
            return Err(if reason == UnavailableReason::RevisionChanged {
                LineageRepoError::StaleRevision
            } else {
                LineageRepoError::Binding("assertion input is unavailable")
            });
        }
        if let Some(identity) = reference.assertion_identity() {
            inputs.extend(self.assertion_available_inputs(
                reference,
                identity,
                published,
                known_version,
            )?);
        } else if matches!(
            reference.kind(),
            EvidenceKind::File
                | EvidenceKind::Artifact
                | EvidenceKind::Timeline
                | EvidenceKind::Report
                | EvidenceKind::Finding
        ) && !(proved_file
            && matches!(
                bound_root,
                RootBinding::File {
                    has_sql_outputs: false
                }
            ))
        {
            let start = timing.as_ref().map(|_| std::time::Instant::now());
            let outputs = self.collect_subject_outputs(reference, bound_root, preloaded_outputs)?;
            if let Some((timing, start)) = timing.zip(start) {
                timing.record_output_query(outputs.len(), start.elapsed());
            }
            inputs.extend(outputs);
        }
        Ok(inputs)
    }

    fn collect_subject_outputs(
        &self,
        reference: &EvidenceRef,
        bound_root: RootBinding,
        preloaded_outputs: Option<Vec<super::super::archive::ArchivedOutputAssertion>>,
    ) -> LineageRepoResult<Vec<(EvidenceRef, Option<super::KnownAssertion>)>> {
        let include_sql = !matches!(
            bound_root,
            RootBinding::Subject {
                has_sql_outputs: false
            }
        );
        if let (RootBinding::Subject { .. }, Some(archived)) = (bound_root, preloaded_outputs) {
            let mut outputs = if include_sql {
                self.sql_output_assertions(reference)?
                    .into_iter()
                    .map(|assertion| (assertion, None))
                    .collect()
            } else {
                Vec::new()
            };
            if outputs.len().saturating_add(archived.len()) > 4096 {
                return Err(LineageRepoError::Limit("availability references"));
            }
            outputs.extend(archived.into_iter().map(|out| {
                (
                    out.assertion.clone(),
                    Some(super::KnownAssertion::Archived(Box::new(out))),
                )
            }));
            return Ok(outputs);
        }
        Ok(self
            .output_assertions_with_records(reference, include_sql)?
            .into_iter()
            .map(|(assertion, record)| {
                (
                    assertion,
                    record.map(|r| super::KnownAssertion::Version(Box::new(r))),
                )
            })
            .collect())
    }

    fn assertion_available_inputs(
        &self,
        reference: &EvidenceRef,
        identity: &domain::evidence_lineage::AssertionIdentity,
        published: Option<&AssertionSemanticVersion>,
        known_version: Option<super::KnownAssertion>,
    ) -> LineageRepoResult<Vec<(EvidenceRef, Option<super::KnownAssertion>)>> {
        if let Some(version) = published.filter(|version| version.identity() == identity) {
            let subject = &version.definition().subject;
            let mut inputs = vec![(subject.clone(), None)];
            inputs.extend(
                self.required_inputs(reference, subject)?
                    .into_iter()
                    .map(|input| (input, None)),
            );
            return Ok(inputs);
        }
        let record = match known_version {
            Some(super::KnownAssertion::Archived(archived)) => {
                if let Some(sql) = self.sql_version(identity.case_id(), identity.version_id())? {
                    sql
                } else {
                    if archived.assertion.assertion_identity() != Some(identity) {
                        return Err(LineageRepoError::Binding("assertion logical key"));
                    }
                    let mut inputs = vec![(archived.subject.clone(), None)];
                    let mut required = self.sql_required_inputs(identity, &archived.subject)?;
                    if required.is_empty() && archived.relation.requires_input() {
                        required = archived.fixed_inputs;
                    }
                    inputs.extend(required.into_iter().map(|input| (input, None)));
                    return Ok(inputs);
                }
            }
            Some(super::KnownAssertion::Version(known)) => self
                .sql_version(identity.case_id(), identity.version_id())?
                .unwrap_or(*known),
            None => self
                .version(identity.case_id(), identity.version_id())?
                .ok_or(LineageRepoError::NotFound("assertion reference"))?,
        };
        if record.version.identity() != identity {
            return Err(LineageRepoError::Binding("assertion logical key"));
        }
        let subject = &record.version.definition().subject;
        let mut inputs = vec![(subject.clone(), None)];
        inputs.extend(
            self.required_inputs_with_record(reference, subject, Some(&record))?
                .into_iter()
                .map(|input| (input, None)),
        );
        Ok(inputs)
    }

    pub(super) fn projection_receipt_inputs(
        &self,
        reference: &EvidenceRef,
        dependencies: &[SourceRevisionRef],
        published: Option<&AssertionSemanticVersion>,
    ) -> LineageRepoResult<Vec<EvidenceRef>> {
        self.require_input_source(reference, dependencies)?;
        let Some(identity) = reference.assertion_identity() else {
            return Ok(vec![]);
        };
        let version = self.assertion_version(identity, published)?;
        Ok(std::iter::once(version.definition().subject.clone())
            .chain(version.definition().fixed_inputs.iter().cloned())
            .collect())
    }

    pub(in super::super) fn store_publication_reference(
        &self,
        reference: &EvidenceRef,
        validation: &mut PublicationValidation<'_>,
    ) -> LineageRepoResult<String>
    where
        M: crate::CaseWriteMode,
    {
        match validation {
            PublicationValidation::Ordinary => self.require_reference(reference)?,
            PublicationValidation::Report(proof) => proof.require(reference)?,
            PublicationValidation::Projection(validation, _) => {
                if reference.assertion_identity().is_some() {
                    validation.require_available(self, reference)?;
                } else if let Some(generation) = reference
                    .generation()
                    .filter(|_| reference.receipt_ref().is_none())
                {
                    validation.require_generation(self, generation)?;
                    self.require_reference_with_generation(reference, Some(generation))?;
                } else {
                    validation.require(
                        self,
                        reference,
                        Requirement::Registered,
                        None,
                        RootBinding::Unverified,
                    )?;
                }
                validation.require_receipt_inputs(self, reference)?;
                return validation.registered.store(self, reference);
            }
        }
        self.store_reference_body(reference)
    }
}
