pub fn read(session: &persistence_source::SourceReadSession) {
    let handle: persistence_source::store::SourceReadHandle = session.require_store().unwrap();
    let _ = handle.read_snapshot();
    let optional: Option<persistence_source::store::SourceReadHandle> =
        session.open_store().unwrap();
    let _ = optional.map(|handle| handle.read_snapshot());
    let _ = persistence_source::repositories::artifact_repo::ArtifactRepo::new(session).count();
}
pub fn generic<S: persistence_source::SourceReadAccess + ?Sized>(session: &S) {
    let _ = session.read();
    let _ = session.data_version();
}
pub fn dynamic(
    session: &dyn persistence_source::SourceReadAccess<Mode = persistence_source::ReadOnly>,
) {
    let _ = session.read();
    let _ = session.data_version();
}
pub fn snapshot(session: &mut persistence_source::SourceReadSession) {
    let _ = session.with_read_snapshot(|snapshot| {
        let handle: persistence_source::store::SourceReadHandle = snapshot.require_store()?;
        let _ = handle.read_snapshot();
        let optional: Option<persistence_source::store::SourceReadHandle> =
            snapshot.open_store()?;
        let _ = optional.map(|handle| handle.read_snapshot());
        persistence_source::repositories::artifact_repo::ArtifactRepo::new(snapshot).count()
    });
}
pub fn write(session: &mut persistence_source::SourceWriteSession) {
    let _ = session.with_immediate_tx(|tx| tx.bind_generation("source.fjall"));
    let _ = persistence_source::repositories::artifact_repo::ArtifactRepo::new(session)
        .delete_analysis_outputs_in_transaction("file", "parser");
}

pub fn write_store(session: &persistence_source::SourceWriteSession) {
    let _ = session.require_store().unwrap().write_raw(
        persistence_source::store::test_fixtures::KeyspaceName::Meta,
        b"contract".to_vec(),
        b"permitted".to_vec(),
        persistence_source::store::PersistMode::SyncAll,
    );
}
