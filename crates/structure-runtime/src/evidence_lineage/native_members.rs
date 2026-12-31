use domain::evidence_lineage::{
    Confidence, EvidenceRef, EvidenceScope, LineageRelationKind, VerificationKind,
};
use evidence_access::storage_pools::MdRaidMemberOrigin;

use super::{
    definition::{append, Fact},
    preparation::LineagePreparation,
    LineagePublicationError, LineagePublicationResult,
};
use crate::structure_runtime::native_discovery::{DerivedPublicationResult, NativeStoragePlan};

pub(super) fn prepare(
    result: &DerivedPublicationResult,
    prepared: &mut LineagePreparation,
) -> LineagePublicationResult<()> {
    let NativeStoragePlan::Md(plan) = &result.plan.plan else {
        return Ok(());
    };
    for member in &plan.members {
        let paths = match &member.origin {
            MdRaidMemberOrigin::Direct { source_path, .. } => vec![source_path.as_str()],
            MdRaidMemberOrigin::Lvm { identity, .. } => identity
                .pv_sources
                .iter()
                .map(|source| source.source_path.as_str())
                .collect(),
        };
        let mut inputs = Vec::new();
        for path in paths {
            let (index, _) = plan
                .source_content
                .iter()
                .enumerate()
                .find(|(_, content)| content.source_path() == path)
                .ok_or(LineagePublicationError::Binding)?;
            let parent = result
                .plan
                .parents
                .get(index)
                .ok_or(LineagePublicationError::Binding)?;
            inputs.push(EvidenceRef::source_revision(parent.capture.source.clone())?);
        }
        let inputs = inputs
            .into_iter()
            .map(|input| Ok((input.canonical_id()?, input)))
            .collect::<LineagePublicationResult<std::collections::BTreeMap<_, _>>>()?
            .into_values()
            .collect();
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
                inputs,
                support_groups: vec![],
                native_versions: result.version.native_versions.clone(),
                confidence: Confidence::Corroborated,
                rule: "native-member-mapping-v1",
                relation: LineageRelationKind::Observation,
                verification: VerificationKind::NativeConsistency,
                coverage: None,
                payload: serde_json::to_value(member)?,
                record: None,
            },
        )?;
    }
    Ok(())
}
