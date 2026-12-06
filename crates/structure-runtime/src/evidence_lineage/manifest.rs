use domain::evidence_lineage::{
    AssertionDefinition, AssertionSemanticVersion, Confidence, EvidenceRef, LineageRelationKind,
};
use domain::structure::canonical_identity;
use serde::{Deserialize, Serialize};

use super::{page_storage, LineageManifest, LineagePublicationResult};

pub(super) const PROJECTION: &str =
    persistence_sqlite::repositories::evidence_lineage_repo::NATIVE_EXECUTION_PROJECTION;
pub(super) const INVESTIGATION: &str = "native-investigation-v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LineageCheckpoint {
    pub case_id: String,
    pub intent_id: String,
    pub assertion_version_id: String,
    pub manifest_sha256: String,
}

pub(super) fn assertion(
    manifest: &LineageManifest,
) -> LineagePublicationResult<AssertionSemanticVersion> {
    let binding = &manifest.binding;
    let source = binding.receipt.generation().source_revision();
    let subject = EvidenceRef::source_revision(source.clone())?;
    Ok(AssertionSemanticVersion::new(AssertionDefinition {
        case_id: source.case_id.clone(),
        logical_key: canonical_identity("native-lineage-sealed-manifest-v1", binding)?,
        subject,
        predicate: "sealed-native-execution-facts".into(),
        scope: manifest.verification.scope.clone(),
        native_versions: vec![],
        fixed_inputs: vec![],
        support_groups: vec![],
        confidence: Confidence::Candidate,
        assessment_rule: "sealed-native-lineage-pages-v1".into(),
        parser_id: binding.parser_id.clone(),
        parser_version: binding.parser_version.clone(),
        policy_version: binding.policy_version.clone(),
        payload: serde_json::json!({
            "manifest":manifest,
            "manifestSha256":page_storage::manifest_digest(manifest)?,
        }),
    })?)
}

pub(super) fn checkpoint(
    manifest: &LineageManifest,
) -> LineagePublicationResult<LineageCheckpoint> {
    checkpoint_for_projection(manifest, PROJECTION)
}

pub(super) fn checkpoint_for_projection(
    manifest: &LineageManifest,
    projection: &str,
) -> LineagePublicationResult<LineageCheckpoint> {
    let version = assertion(manifest)?;
    let publication_digest = domain::structure::canonical_identity_digest(
        "evidence-lineage-publication-manifest-v1",
        &(&version, LineageRelationKind::Observation),
    )?;
    Ok(LineageCheckpoint {
        case_id: manifest.binding.owner.key.case_id.clone(),
        intent_id: canonical_identity(
            "lineage-projection-intent-v1",
            &(version.identity(), projection, publication_digest),
        )?,
        assertion_version_id: version.identity().version_id().into(),
        manifest_sha256: page_storage::manifest_digest(manifest)?,
    })
}

pub(super) fn has_investigation(manifest: &LineageManifest) -> bool {
    manifest.fact_count > 1
        && matches!(&manifest.origin, super::LineageOrigin::Snapshot { analysis_profile: Some(profile), .. }
        if profile == crate::structure_runtime::native_processing::NATIVE_PROCESSING_ADAPTER
            || profile == crate::structure_runtime::native_topology::NATIVE_TOPOLOGY_ADAPTER)
}
pub(super) fn execution(
    manifest: &LineageManifest,
) -> LineagePublicationResult<domain::evidence_lineage::ExecutionEvidenceLink> {
    super::publication::execution_link(
        &manifest.binding,
        &super::pages::PreparedFact {
            version: assertion(manifest)?,
            relation: LineageRelationKind::Observation,
            verification: manifest.verification.kind,
            coverage: manifest.verification.coverage.clone(),
            record: None,
        },
    )
}
