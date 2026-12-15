// error-code: E0277
pub fn write(session: &persistence_sqlite::CaseReadSession, case: &domain::CaseMeta) {
    let _ = persistence_sqlite::repositories::case_repo::CaseRepo::create_in(session, case);
}
