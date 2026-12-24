use domain::evidence_lineage::{
    AssertionDefinition, AssertionSemanticVersion, Confidence, EvidenceRef, LineageRelationKind,
};
use domain::structure::canonical_identity;
use serde::{Deserialize, Serialize};

use super::{page_storage, LineageManifest, LineagePublicationResult};

pub(super) const PROJECTION: &str = persistence_sqlite::repositories::NATIVE_EXECUTION_PROJECTION;
pub(super) const INVESTIGATION: &str =
    persistence_sqlite::repositories::NATIVE_INVESTIGATION_PROJECTION;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LineageCheckpoint {
    pub case_id: String,
    pub intent_id: String,
    pub assertion_version_id: String,
    pub manifest_sha256: String,
}

pub(super) struct ManifestIdentity {
    pub version: AssertionSemanticVersion,
    pub publication_sha256: String,
    manifest_sha256: String,
}

impl ManifestIdentity {
    pub fn new(manifest: &LineageManifest) -> LineagePublicationResult<Self> {
        Self::from_digest(manifest, page_storage::manifest_digest(manifest)?)
    }

    pub(super) fn from_digest(
        manifest: &LineageManifest,
        manifest_sha256: String,
    ) -> LineagePublicationResult<Self> {
        let version = assertion(manifest, &manifest_sha256)?;
        let publication_sha256 = domain::structure::canonical_identity_digest(
            "evidence-lineage-publication-manifest-v1",
            &(&version, LineageRelationKind::Observation),
        )?;
        Ok(Self {
            version,
            publication_sha256,
            manifest_sha256,
        })
    }

    pub fn checkpoint(&self, projection: &str) -> LineagePublicationResult<LineageCheckpoint> {
        Ok(LineageCheckpoint {
            case_id: self.version.identity().case_id().into(),
            intent_id: canonical_identity(
                "lineage-projection-intent-v1",
                &(
                    self.version.identity(),
                    projection,
                    &self.publication_sha256,
                ),
            )?,
            assertion_version_id: self.version.identity().version_id().into(),
            manifest_sha256: self.manifest_sha256.clone(),
        })
    }

    pub fn execution(
        &self,
        manifest: &LineageManifest,
    ) -> LineagePublicationResult<domain::evidence_lineage::ExecutionEvidenceLink> {
        super::publication::execution_link(
            &manifest.binding,
            &super::pages::PreparedFact {
                version: self.version.clone(),
                relation: LineageRelationKind::Observation,
                verification: manifest.verification.kind,
                coverage: manifest.verification.coverage.clone(),
                record: None,
            },
        )
    }
}

fn assertion(
    manifest: &LineageManifest,
    manifest_sha256: &str,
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
            "manifestSha256":manifest_sha256,
        }),
    })?)
}

pub(super) fn has_investigation(manifest: &LineageManifest) -> bool {
    manifest.fact_count > 1
        && matches!(&manifest.origin, super::LineageOrigin::Snapshot { analysis_profile: Some(profile), .. }
        if profile == crate::structure_runtime::native_processing::NATIVE_PROCESSING_ADAPTER
            || profile == crate::structure_runtime::native_topology::NATIVE_TOPOLOGY_ADAPTER)
}
