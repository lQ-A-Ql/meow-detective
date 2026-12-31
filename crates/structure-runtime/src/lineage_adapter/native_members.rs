use domain::evidence_lineage::{
    Confidence, EvidenceRef, EvidenceScope, LineageRelationKind, VerificationKind,
};
use persistence_sqlite::repositories::SnapshotExecutionEvidence;

use super::{
    definition::{append, Fact},
    preparation::LineagePreparation,
    LineagePublicationResult,
};
use crate::structure_runtime::native_discovery::{DerivedPublicationResult, NativeStoragePlan};

pub(super) fn prepare(
    result: &DerivedPublicationResult,
    evidence: &SnapshotExecutionEvidence,
    prepared: &mut LineagePreparation,
) -> LineagePublicationResult<()> {
    let NativeStoragePlan::Md(plan) = &result.plan.plan else {
        return Ok(());
    };
    for (index, member) in plan.members.iter().enumerate() {
        let (payload, inputs) = evidence.native_member(index)?;
        append(
            prepared,
            Fact {
                subject: EvidenceRef::object_version(
                    &result.capture.source.case_id,
                    result.version.id.clone(),
                )?,
                predicate: "native-derived-member",
                native_identity: Some(member.superblock.dev_number.to_string()),
                scope: EvidenceScope::subject(),
                inputs: inputs.to_vec(),
                support_groups: vec![],
                native_versions: result.version.native_versions.clone(),
                confidence: Confidence::Corroborated,
                rule: "native-member-mapping-v1",
                relation: LineageRelationKind::Observation,
                verification: VerificationKind::NativeConsistency,
                coverage: None,
                payload: payload.clone(),
                record: None,
            },
        )?;
    }
    Ok(())
}
