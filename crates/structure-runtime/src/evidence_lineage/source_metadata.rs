use domain::evidence_lineage::{
    Confidence, EvidenceRef, EvidenceScope, LineageRelationKind, VerificationKind,
};
use domain::structure::SourceRevisionRef;
use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;

use super::{
    definition::{append, Fact},
    preparation::LineagePreparation,
    LineagePublicationResult,
};

pub(super) fn prepare(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    source: &SourceRevisionRef,
    kind: &str,
    digest: &str,
    prepared: &mut LineagePreparation,
) -> LineagePublicationResult<()> {
    let parents = SourceRevisionRepo::new(connection).inputs(&source.case_id, &source.source_id)?;
    let inputs = parents
        .into_iter()
        .map(EvidenceRef::source_revision)
        .collect::<Result<Vec<_>, _>>()?;
    append(
        prepared,
        Fact {
            subject: EvidenceRef::source_revision(source.clone())?,
            predicate: "native-published-metadata",
            native_identity: Some(kind.into()),
            scope: EvidenceScope::subject(),
            inputs,
            support_groups: vec![],
            native_versions: vec![],
            confidence: Confidence::Candidate,
            rule: "native-explicit-metadata-v1",
            relation: LineageRelationKind::Observation,
            verification: VerificationKind::MetadataAnalysis,
            coverage: None,
            payload: serde_json::json!({"nativeKind":kind,"sourceRevision":source}),
            record: Some(serde_json::json!({"outputSha256":digest})),
        },
    )
}
