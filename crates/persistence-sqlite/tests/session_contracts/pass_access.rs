pub fn read<S: persistence_sqlite::CaseReadAccess + ?Sized>(session: &S) {
    let _ = persistence_sqlite::repositories::case_repo::CaseRepo::find_by_id_in(
        session, &domain::CaseId("case".into()),
    );
}
pub fn write(session: &mut persistence_sqlite::CaseWriteSession, case: &domain::CaseMeta) {
    let _ = session.with_immediate_tx(|tx| {
        persistence_sqlite::repositories::case_repo::CaseRepo::create_in(tx, case)
    });
}
