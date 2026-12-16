pub fn read<S: persistence_sqlite::CaseReadAccess + ?Sized>(session: &S) {
    let _ = persistence_sqlite::notebook::steps_revision(session, "case");
    let _ = persistence_sqlite::notebook::list_steps(session, "case", &Default::default());
}

pub fn write(session: &mut persistence_sqlite::CaseWriteSession) {
    let _ = session.with_immediate_tx(|tx| tx.current_schema_version());
}

pub fn steps(
    session: &dyn persistence_sqlite::CaseReadAccess<Mode = persistence_sqlite::ReadOnly>,
) {
    read(session);
}

pub fn repository_read(session: &persistence_sqlite::CaseReadSession) {
    let _ = persistence_sqlite::repositories::case_repo::CaseRepo::new(session).list_all();
}

pub fn repository_write(session: &persistence_sqlite::CaseWriteSession) {
    let repository = persistence_sqlite::repositories::case_repo::CaseRepo::new(session);
    let case = repository.list_all().unwrap().remove(0);
    repository.delete(&case.id).unwrap();
}

pub fn commit_fence(session: &mut persistence_sqlite::CaseWriteSession) {
    let _: persistence_sqlite::DbResult<_> = session.with_commit_fence(
        || false,
        |owner| owner.with_immediate_tx(|tx| tx.current_schema_version()),
    );
}
