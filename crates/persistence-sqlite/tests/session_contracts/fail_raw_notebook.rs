// error-code: E0624
// error-message: list_steps
pub fn read(repo: &persistence_sqlite::repositories::notebook_repo::NotebookRepo<'_>) {
    let _ = repo.list_steps("case", &Default::default());
}
