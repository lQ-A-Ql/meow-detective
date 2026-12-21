use std::collections::BTreeSet;

use domain::evidence_lineage::{
    AssertionIdentity, AssertionSemanticVersion, EvidenceRef, UnavailableReason,
};

use super::{EvidenceLineageRepo, LineageRepoError, LineageRepoResult, SourceState};

pub(in super::super) struct ReportInputProof {
    references: BTreeSet<String>,
}

impl ReportInputProof {
    pub(super) fn new<M: crate::CaseWriteMode>(
        repository: &EvidenceLineageRepo<'_, M>,
        version: &AssertionSemanticVersion,
        source: &SourceState,
        internal: &[&AssertionIdentity],
    ) -> LineageRepoResult<Self> {
        let definition = version.definition();
        let mut references = BTreeSet::from([definition.subject.canonical_id()?]);
        for input in &definition.fixed_inputs {
            let identity = input.assertion_identity();
            let verified_page_member = source.binding.archive.is_some()
                && definition.predicate == "report-input-page"
                && matches!(
                    input.kind(),
                    domain::evidence_lineage::EvidenceKind::File
                        | domain::evidence_lineage::EvidenceKind::Artifact
                )
                && input.generation() == Some(&source.binding.generation);
            if !verified_page_member
                && identity != Some(&source.binding.analysis)
                && !internal.iter().any(|expected| identity == Some(*expected))
            {
                repository.require_reference(input)?;
                repository.store_reference_body(input)?;
                let available = repository.availability(input)?;
                if !available.is_available() {
                    return Err(
                        if available
                            .gaps()
                            .iter()
                            .any(|gap| gap.reason() == UnavailableReason::RevisionChanged)
                        {
                            LineageRepoError::StaleRevision
                        } else {
                            LineageRepoError::Binding("report external input")
                        },
                    );
                }
            }
            references.insert(input.canonical_id()?);
        }
        Ok(Self { references })
    }

    pub(in super::super) fn require(&self, reference: &EvidenceRef) -> LineageRepoResult<()> {
        if !self.references.contains(&reference.canonical_id()?) {
            return Err(LineageRepoError::Binding("report reference proof"));
        }
        Ok(())
    }
}
