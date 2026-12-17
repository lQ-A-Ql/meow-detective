// error-code: E0277
// error-message: CaseWriteMode
pub fn record(
    repo: &persistence_sqlite::repositories::InvestigationStepRepo<
        '_,
        persistence_sqlite::ReadOnly,
    >,
    step: &persistence_sqlite::repositories::InvestigationStep,
) {
    let _ = repo.record_step(step);
}
