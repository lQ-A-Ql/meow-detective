use domain::evidence_lineage::{ExecutionEvidenceLink, LineageRelationKind};

use super::super::{
    EvidenceLineageRepo, LineageRepoError, LineageRepoResult, SealedLineageFact,
    SnapshotExecutionEvidence,
};

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
    pub fn validate_archive_record(
        &self,
        fact: &SealedLineageFact,
        execution: &ExecutionEvidenceLink,
        evidence: &SnapshotExecutionEvidence,
        object_version: Option<&domain::structure::StorageObjectVersion>,
    ) -> LineageRepoResult<()> {
        let definition = fact.version.definition();
        use domain::evidence_lineage::EvidenceKind;
        let generation = execution.verification().receipt().generation();
        let object_version = (definition.subject.kind() == EvidenceKind::Artifact)
            .then_some(object_version)
            .flatten();
        if !definition.support_groups.is_empty()
            || definition.subject.generation() != Some(generation)
            || definition.fixed_inputs.is_empty()
            || definition.fixed_inputs.iter().any(|input| {
                if let Some(id) = input.object_version_id() {
                    input.case_id() != generation.case_id()
                        || object_version.is_none_or(|version| &version.id != id)
                } else {
                    input.source() != Some(generation.source_revision())
                        || input.generation().is_some_and(|g| g != generation)
                }
            })
            || execution.subject().assertion_identity() != Some(fact.version.identity())
            || execution.verification().scope() != &definition.scope
            || definition.policy_version != evidence.receipt.policy_version
            || definition.parser_id != evidence.receipt.verifier_id
            || execution.verification().receipt().id() != evidence.receipt.id
        {
            return Err(LineageRepoError::Binding("archive record scope"));
        }
        validate_archive_object_version(definition, object_version)?;
        validate_archive_fact_shape(definition, fact.relation, evidence)?;
        self.require_snapshot_member(
            execution,
            &definition.subject,
            evidence,
            Some(&fact.version),
        )
    }
}

fn validate_archive_object_version(
    definition: &domain::evidence_lineage::AssertionDefinition,
    object_version: Option<&domain::structure::StorageObjectVersion>,
) -> LineageRepoResult<()> {
    let inputs = &definition.fixed_inputs;
    let mapping_matches = match object_version {
        Some(version) => {
            inputs
                .iter()
                .filter(|input| input.object_version_id().is_some())
                .count()
                == 1
                && definition.native_versions.len() == version.native_versions.len()
                && version
                    .native_versions
                    .iter()
                    .all(|native| definition.native_versions.contains(native))
        }
        None => definition.native_versions.is_empty(),
    };
    if !mapping_matches {
        return Err(LineageRepoError::Binding("archive object version"));
    }
    Ok(())
}

fn validate_archive_fact_shape(
    definition: &domain::evidence_lineage::AssertionDefinition,
    relation: LineageRelationKind,
    evidence: &SnapshotExecutionEvidence,
) -> LineageRepoResult<()> {
    use domain::evidence_lineage::EvidenceKind;
    let inputs = &definition.fixed_inputs;
    let valid = match (
        definition.subject.kind(),
        definition.predicate.as_str(),
        relation,
    ) {
        (EvidenceKind::File, "native-namespace-record", LineageRelationKind::Observation) => {
            inputs.len() == 1 && inputs[0].kind() == EvidenceKind::SourceRevision
        }
        (
            EvidenceKind::Artifact,
            "native-parser-record",
            LineageRelationKind::ContentDependency,
        ) => {
            inputs
                .iter()
                .filter(|i| i.kind() == EvidenceKind::SourceRevision)
                .count()
                == 1
                && inputs.iter().all(|i| {
                    matches!(
                        i.kind(),
                        EvidenceKind::SourceRevision
                            | EvidenceKind::File
                            | EvidenceKind::ObjectVersion
                    )
                })
                && inputs
                    .iter()
                    .filter(|i| i.kind() == EvidenceKind::File)
                    .count()
                    <= 1
        }
        (
            EvidenceKind::Timeline,
            "native-timeline-record",
            LineageRelationKind::ContentDependency,
        ) => inputs.len() == 1 && evidence.analysis_profile.as_deref() == Some("native-processing"),
        _ => false,
    };
    if !valid {
        return Err(LineageRepoError::Binding("archive fact type"));
    }
    Ok(())
}
