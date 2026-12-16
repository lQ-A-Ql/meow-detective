// error-code: E0624
// error-message: steps_revision
pub fn read(repo: &persistence_sqlite::repositories::NotebookRepo<'_>) {
    let _ = repo.steps_revision("case");
}
