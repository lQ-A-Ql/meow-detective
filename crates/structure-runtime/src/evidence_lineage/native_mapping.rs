use domain::evidence_lineage::{
    Confidence, EvidenceRef, EvidenceScope, LineageRelationKind, VerificationKind,
};
use domain::structure::{SourceRevisionRef, StorageObjectVersion};

use super::{
    definition::{append, Fact},
    preparation::LineagePreparation,
    LineagePublicationResult,
};

pub(super) fn prepare(
    prepared: &mut LineagePreparation,
    source: &SourceRevisionRef,
    version: &StorageObjectVersion,
    parents: Vec<SourceRevisionRef>,
) -> LineagePublicationResult<()> {
    let inputs = parents
        .into_iter()
        .map(EvidenceRef::source_revision)
        .collect::<Result<Vec<_>, _>>()?;
    let object = EvidenceRef::object_version(&source.case_id, version.id.clone())?;
    append(
        prepared,
        Fact {
            subject: object.clone(),
            predicate: "native-derived-mapping",
            native_identity: None,
            scope: EvidenceScope::subject(),
            inputs: inputs.clone(),
            support_groups: vec![],
            native_versions: version.native_versions.clone(),
            confidence: Confidence::Corroborated,
            rule: "validated-native-mapping-v1",
            relation: LineageRelationKind::Observation,
            verification: VerificationKind::NativeConsistency,
            coverage: None,
            payload: serde_json::to_value(version)?,
            record: None,
        },
    )?;
    append(
        prepared,
        Fact {
            subject: EvidenceRef::source_revision(source.clone())?,
            predicate: "native-derived-source",
            native_identity: None,
            scope: EvidenceScope::subject(),
            inputs: std::iter::once(object).chain(inputs).collect(),
            support_groups: vec![],
            native_versions: version.native_versions.clone(),
            confidence: Confidence::Corroborated,
            rule: "validated-native-publication-v1",
            relation: LineageRelationKind::Observation,
            verification: VerificationKind::NativeConsistency,
            coverage: None,
            payload: serde_json::json!({"objectVersion":version.id,"mappingSha256":version.mapping_sha256}),
            record: None,
        },
    )
}
