use domain::artifact_query::ArtifactRow;
#[cfg(feature = "test-fixtures")]
use domain::artifact_query::FamilyCount;
#[cfg(feature = "test-fixtures")]
use persistence_source::repositories::ArtifactRepo;
#[cfg(feature = "test-fixtures")]
use persistence_source::SourceReadAccess;

#[cfg(feature = "test-fixtures")]
use super::ArtifactServiceError;

#[cfg(feature = "test-fixtures")]
pub fn get_artifact_family_counts(
    conn: &(impl SourceReadAccess + ?Sized),
) -> Result<Vec<FamilyCount>, ArtifactServiceError> {
    Ok(ArtifactRepo::new(conn)
        .count_by_family()?
        .into_iter()
        .map(|(family, count)| FamilyCount { family, count })
        .collect())
}

pub(crate) fn artifact_to_row(artifact: &domain::Artifact) -> ArtifactRow {
    ArtifactRow {
        id: artifact.id.0.clone(),
        artifact_type: artifact.family.clone(),
        title: artifact.title.clone(),
        summary: artifact.summary.clone(),
        source_object_id: artifact
            .source_object_id
            .as_ref()
            .map(|source_id| source_id.0.clone()),
        extractor_id: artifact.extractor_id.clone(),
        extractor_version: artifact.extractor_version.clone(),
        confidence: artifact.confidence,
        source_attribution: artifact.source_attribution.clone(),
        created_at: artifact.created_at.to_rfc3339(),
        attrs: artifact.attrs.clone(),
        evidence_ref: None,
        origin: None,
        source_ref: None,
    }
}
