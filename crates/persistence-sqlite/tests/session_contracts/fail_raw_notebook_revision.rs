// error-code: E0624
// error-message: steps_revision
pub fn read(repo: &persistence_sqlite::repositories::notebook_repo::NotebookRepo<'_>) {
    let _ = repo.steps_revision("case");
}
