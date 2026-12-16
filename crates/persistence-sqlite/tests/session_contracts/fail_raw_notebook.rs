// error-code: E0624
// error-message: list_steps
pub fn read(repo: &persistence_sqlite::repositories::NotebookRepo<'_>) {
    let _ = repo.list_steps("case", &Default::default());
}
