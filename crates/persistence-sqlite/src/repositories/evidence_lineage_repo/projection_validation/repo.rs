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

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
    pub(super) fn projection_available_inputs(
        &self,
        reference: &EvidenceRef,
        published: Option<&AssertionSemanticVersion>,
        generation: Option<&GenerationRef>,
        registered: &RegisteredReferences,
        timing: Option<&mut timing::ValidationTiming>,
        bound_root: RootBinding,
    ) -> LineageRepoResult<Vec<EvidenceRef>>
    where
        M: crate::CaseWriteMode,
    {
        // The archive checks this exact File body before this walk. The caller's
        // generation proof has also checked current revision in this write view.
        // Neither proof applies to descendants or to ordinary availability reads.
        let proved_file = matches!(bound_root, RootBinding::File { .. })
            && reference.kind() == EvidenceKind::File
            && generation.is_some();
        if !proved_file && reference.assertion_identity().is_none() {
            self.require_reference_with_generation(reference, generation)?;
        }
        let (gap, mut inputs) = if proved_file {
            (None, vec![])
        } else if reference.object_version_id().is_some() {
            let (gap, parents) = self.object_availability(reference, &|_| None)?;
            (
                gap,
                parents
                    .into_iter()
                    .map(EvidenceRef::source_revision)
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
            let version = self.assertion_version(identity, published)?;
            let subject = &version.definition().subject;
            inputs.push(subject.clone());
            inputs.extend(self.required_inputs(reference, subject)?);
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
            let outputs = self.output_assertions(reference)?;
            if let Some((timing, start)) = timing.zip(start) {
                timing.record_output_query(outputs.len(), start.elapsed());
            }
            inputs.extend(outputs);
        }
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
