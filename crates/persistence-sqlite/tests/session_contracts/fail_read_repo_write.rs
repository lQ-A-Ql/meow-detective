// error-code: E0277
// error-message: CaseWriteMode
pub fn write(session: &persistence_sqlite::CaseReadSession) {
    let repository = persistence_sqlite::repositories::case_repo::CaseRepo::new(session);
    let case = repository.list_all().unwrap().remove(0);
    repository.delete(&case.id).unwrap();
}
