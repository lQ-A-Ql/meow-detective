// error-code: E0624
pub fn read(repo: &persistence_sqlite::repositories::notebook_repo::NotebookRepo<'_>) {
    let _ = repo.list_steps("case", &Default::default());
    let _ = repo.steps_revision("case");
}
