// error-code: E0277
pub fn write(session: &persistence_source::SourceReadSession) {
    let _ = persistence_source::repositories::artifact_repo::ArtifactRepo::new(session)
        .delete_analysis_outputs_in_transaction("file", "parser");
}
