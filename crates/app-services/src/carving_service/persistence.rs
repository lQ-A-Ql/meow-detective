use super::CarvingError;
use domain::{evidence_task::CarvedArtifact, structure::SourceRevisionRef};
use domain::{Artifact, ArtifactId, CaseId, DataSourceId, GraphNode, NodeType};
use evidence_core::carving::CarveCandidate;
use persistence_source::repositories::ArtifactRepo;
use persistence_source::repositories::GraphRepo;
use persistence_source::repositories::SourceMetaRepo;
use persistence_source::repositories::ARTIFACT_CURSOR_REVISION_KEY;
use persistence_source::SourceWriteSession;
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) fn persist(
    conn: &mut SourceWriteSession,
    case_root: &std::path::Path,
    case: &CaseId,
    source: &DataSourceId,
    source_revision: &SourceRevisionRef,
    candidates: &[CarveCandidate],
    cancel: &AtomicBool,
) -> Result<Vec<CarvedArtifact>, CarvingError> {
    let repo = ArtifactRepo::new(conn);
    let mut output = Vec::with_capacity(candidates.len());
    let mut nodes = Vec::new();
    let mut artifacts = Vec::new();
    for candidate in candidates {
        let artifact = artifact(candidate, source_revision)?;
        if let Some(previous) = repo.find_by_id(&artifact.id.0)? {
            output.push(super::access::from_artifact(
                &previous,
                source,
                source_revision,
            )?);
        } else {
            nodes.push(GraphNode {
                id: artifact.id.0.clone(),
                case_id: case.0.clone(),
                node_type: NodeType::Artifact,
                label: artifact.title.clone(),
                summary: artifact.summary.clone(),
                tags: vec![
                    "carving".into(),
                    artifact.family.trim_start_matches("carving.").into(),
                ],
                created_at: artifact.created_at.to_rfc3339(),
            });
            output.push(super::access::from_artifact(
                &artifact,
                source,
                source_revision,
            )?);
            artifacts.push(artifact);
        }
    }
    if artifacts.is_empty() {
        return Ok(output);
    }
    let mut staged = analysis_core::analysis_service::stage_native_records(
        conn,
        case_root,
        &source.0,
        &artifacts,
        &[],
    )?;
    let mut publication = None;
    conn.with_immediate_tx(|transaction| {
        publication = Some(staged.bind(transaction)?);
        GraphRepo::new(transaction).insert_nodes_in_transaction(&nodes)?;
        if !nodes.is_empty() {
            SourceMetaRepo::new(transaction).bump_revision(ARTIFACT_CURSOR_REVISION_KEY)?;
        }
        if cancel.load(Ordering::Acquire) {
            return Err(CarvingError::Cancelled);
        }
        Ok(())
    })?;
    drop(publication);
    staged.commit();
    Ok(output)
}

fn artifact(
    candidate: &CarveCandidate,
    source_revision: &SourceRevisionRef,
) -> Result<Artifact, CarvingError> {
    let length = candidate
        .length
        .ok_or(CarvingError::InvalidProvenance("Unverified carving length"))?;
    let digest = candidate
        .sha256
        .as_ref()
        .ok_or(CarvingError::InvalidProvenance("Unverified carving digest"))?;
    let identity = serde_json::json!([
        candidate.source_id,
        candidate.revision,
        candidate.view,
        candidate.offset,
        length,
        candidate.validator_version,
        digest
    ])
    .to_string();
    let is_zip = candidate.validator_version == evidence_core::carving::ZIP_VALIDATOR_VERSION;
    let family = if is_zip { "carving.zip" } else { "carving.png" };
    let format_name = if is_zip { "ZIP" } else { "PNG" };
    let id = format!(
        "carved-{}:{}",
        format_name.to_ascii_lowercase(),
        hex::encode(Sha256::digest(identity))
    );
    let attrs = serde_json::json!({"dataSourceId":candidate.source_id,"sourceRevision":source_revision,
        "inputFingerprint":candidate.revision,"view":candidate.view,
        "addressSpace":"logicalDisk","offset":candidate.offset,"length":length,"sha256":digest,
        "hashScope":"carvedBytes","validatorVersion":candidate.validator_version,"validation":candidate.reason,"originalFileIdentity":"unknown"});
    Ok(Artifact {
        id: ArtifactId(id),
        family: family.into(),
        title: format!("{format_name} candidate @ {}", candidate.offset),
        summary: format!(
            "{} bytes; structure verified; original file identity unknown",
            length
        ),
        source_object_id: None,
        extractor_id: Some(family.into()),
        extractor_version: Some(candidate.validator_version.into()),
        confidence: Some(0.9),
        source_attribution: Some(candidate.source_id.clone()),
        created_at: chrono::Utc::now(),
        attrs: attrs
            .as_object()
            .expect("carving attributes are an object")
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
    })
}
